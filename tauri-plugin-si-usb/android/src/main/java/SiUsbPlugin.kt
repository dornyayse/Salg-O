package hu.dornyayse.siusb

import android.app.Activity
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.hardware.usb.UsbConstants
import android.hardware.usb.UsbDevice
import android.hardware.usb.UsbDeviceConnection
import android.hardware.usb.UsbEndpoint
import android.hardware.usb.UsbInterface
import android.hardware.usb.UsbManager
import android.os.Build
import android.os.ParcelFileDescriptor
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSArray
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin

/**
 * The Java-side half of reaching a SPORTident station on a phone.
 *
 * Everything here exists because of one platform rule: an Android application may not
 * enumerate USB or open a device without the user's say-so, and the answer to the question
 * arrives as a broadcast, which only a receiver registered from Java can catch. Native code
 * cannot do any of it. So this class lists, asks and opens — and then gets out of the way,
 * handing down a file descriptor that the Rust side drives the bridge chip over.
 *
 * It deliberately contains no protocol, no framing and no reads: those belong with the rest
 * of the timing code, in one language, tested as one thing.
 */

/**
 * A slip for a printer on the cable: which printer, as [SiUsbPlugin.listPrinters] named it,
 * and the bytes, base64 — ESC/POS, already encoded for whatever code page it is in.
 */
@InvokeArg
class UsbPrintArgs {
    lateinit var address: String
    lateinit var data: String
}

/** Which station. The platform's device name, opaque and unique — see the Rust side. */
@InvokeArg
class StationArgs {
    lateinit var name: String
}

@TauriPlugin
class SiUsbPlugin(private val activity: Activity) : Plugin(activity) {

    companion object {
        /** Silicon Labs, whose CP210x bridge is inside a SPORTident station. */
        private const val VENDOR_ID = 0x10c4

        /**
         * SPORTident's own product id. Silicon Labs' generic bridge is 0xea60 and must not
         * match: every other CP210x adapter in the world carries it, and offering one as a
         * timing station is how somebody ends up trying to read cards through an Arduino
         * cable.
         */
        private const val PRODUCT_ID = 0x800a

        /**
         * SPORTident's HID units — a CP2110 bridge rather than a CP210x — which `steel_si`
         * drives over the same descriptor (`transport::cp2110`). The chip's default 0xea80 is
         * not here for the same reason 0xea60 is not above.
         */
        private val HID_PRODUCT_IDS = setOf(0x89c6, 0x88c9)

        /**
         * Package-scoped so no other application can forge the answer to a permission
         * request this one made.
         */
        private const val ACTION_PERMISSION = "hu.dornyayse.siusb.PERMISSION_GRANTED"

        /** Bytes a transfer to a printer carries: a few packets, so a stall is noticed soon. */
        private const val PRINT_CHUNK = 4096

        /** How long a printer may take over one of them before it is taken for stuck. */
        private const val PRINT_TIMEOUT_MS = 5000
    }

    private val usbManager: UsbManager
        get() = activity.getSystemService(Context.USB_SERVICE) as UsbManager

    /**
     * Connections this plugin is holding open, by device name.
     *
     * Held for as long as the station is in use, because the descriptor handed to the Rust
     * side is a *duplicate*: closing this would release the interface underneath a transport
     * that is still reading from it.
     */
    private val connections = mutableMapOf<String, UsbDeviceConnection>()

    /** What is plugged in that could be a station. */
    @Command
    fun listStations(invoke: Invoke) {
        try {
            val stations = JSArray()
            for (device in usbManager.deviceList.values) {
                if (!isAStation(device)) continue
                stations.put(
                    JSObject().apply {
                        put("name", device.deviceName)
                        put("vendorId", device.vendorId)
                        put("productId", device.productId)
                        put("productName", device.productName)
                        put("serialNumber", serialOf(device))
                        put("permitted", usbManager.hasPermission(device))
                    }
                )
            }
            invoke.resolve(JSObject().apply { put("stations", stations) })
        } catch (ex: Exception) {
            invoke.reject(ex.message ?: "could not list USB devices")
        }
    }

    /**
     * Open a station, asking the user first if they have not already agreed.
     *
     * Resolves with a file descriptor the caller owns. It may take as long as somebody
     * takes to read a dialogue, and it may never resolve at all if they walk away — which
     * is why the Rust side calls this from a path a person is already waiting on.
     */
    @Command
    fun openStation(invoke: Invoke) {
        try {
            val args = invoke.parseArgs(StationArgs::class.java)
            val device = usbManager.deviceList.values.firstOrNull { it.deviceName == args.name }
            if (device == null) {
                invoke.reject("that station is not plugged in any more")
                return
            }

            if (usbManager.hasPermission(device)) {
                handOver(device, invoke)
                return
            }
            askThenOpen(device, invoke)
        } catch (ex: Exception) {
            invoke.reject(ex.message ?: "could not open the station")
        }
    }

    /** Let go of a station, so the next thing that wants it can have it. */
    @Command
    fun closeStation(invoke: Invoke) {
        try {
            val args = invoke.parseArgs(StationArgs::class.java)
            connections.remove(args.name)?.close()
            invoke.resolve()
        } catch (ex: Exception) {
            invoke.reject(ex.message ?: "could not release the station")
        }
    }

    // ---- a slip printer on the same cable ------------------------------------------------
    //
    // Here rather than with the Bluetooth printers because what it needs is this class's: the
    // USB manager, and the permission dialogue. Unlike a station it is driven from here whole —
    // a printer of the USB printer class takes raw bytes on one bulk endpoint, so there is no
    // protocol to keep in Rust, and a descriptor handed down would have nothing to do there.

    /**
     * The printers plugged in: every device with an interface of the USB **printer class**
     * that takes bytes, which is how a thermal receipt printer presents itself. Named by
     * vendor and product rather than by the platform's device name, which changes every time
     * the cable is pulled — a remembered printer has to be found again after that.
     */
    @Command
    fun listPrinters(invoke: Invoke) {
        try {
            val printers = JSArray()
            for (device in usbManager.deviceList.values) {
                if (isAStation(device) || printerPipe(device) == null) continue
                printers.put(
                    JSObject().apply {
                        put("address", addressOf(device))
                        put("name", device.productName ?: device.manufacturerName ?: "USB printer")
                    }
                )
            }
            invoke.resolve(JSObject().apply { put("printers", printers) })
        } catch (ex: Exception) {
            invoke.reject(ex.message ?: "could not list USB devices")
        }
    }

    /**
     * Send a slip to a printer on the cable, asking the user first if they have not agreed to
     * this printer before. Answers once every byte has been taken.
     */
    @Command
    fun printUsb(invoke: Invoke) {
        try {
            val args = invoke.parseArgs(UsbPrintArgs::class.java)
            val device = usbManager.deviceList.values.firstOrNull { !isAStation(it) && addressOf(it) == args.address && printerPipe(it) != null }
            if (device == null) {
                invoke.reject("that printer is not plugged in")
                return
            }
            val bytes = android.util.Base64.decode(args.data, android.util.Base64.DEFAULT)
            if (usbManager.hasPermission(device)) {
                write(device, bytes, invoke)
            } else {
                askThen(device, invoke) { write(device, bytes, invoke) }
            }
        } catch (ex: Exception) {
            invoke.reject(ex.message ?: "could not print")
        }
    }

    /** `usb:{vendor}:{product}`, in hexadecimal: the same printer after the cable was pulled. */
    private fun addressOf(device: UsbDevice): String =
        "usb:%04x:%04x".format(device.vendorId, device.productId)

    /** The interface a printer takes bytes on, and its bulk endpoint out; none: not a printer. */
    private fun printerPipe(device: UsbDevice): Pair<UsbInterface, UsbEndpoint>? {
        for (i in 0 until device.interfaceCount) {
            val face = device.getInterface(i)
            if (face.interfaceClass != UsbConstants.USB_CLASS_PRINTER) continue
            for (e in 0 until face.endpointCount) {
                val endpoint = face.getEndpoint(e)
                if (endpoint.type == UsbConstants.USB_ENDPOINT_XFER_BULK && endpoint.direction == UsbConstants.USB_DIR_OUT) {
                    return Pair(face, endpoint)
                }
            }
        }
        return null
    }

    /**
     * Open, claim, write, let go — on a thread of its own, since a transfer waits for the
     * printer and the thread the WebView calls in on must not. The connection is closed after
     * every slip: nothing reads from a printer, and one left claimed could not be printed to
     * by anything else on the phone.
     */
    private fun write(device: UsbDevice, bytes: ByteArray, invoke: Invoke) {
        Thread {
            val pipe = printerPipe(device)
            val connection = usbManager.openDevice(device)
            if (pipe == null || connection == null) {
                connection?.close()
                invoke.reject("the printer is plugged in but would not open")
                return@Thread
            }
            val (face, out) = pipe
            try {
                // Taken from whatever the system attached to it; there is no other way to it.
                if (!connection.claimInterface(face, true)) {
                    invoke.reject("the printer is in use by something else")
                    return@Thread
                }
                var sent = 0
                while (sent < bytes.size) {
                    val length = minOf(PRINT_CHUNK, bytes.size - sent)
                    val wrote = connection.bulkTransfer(out, bytes, sent, length, PRINT_TIMEOUT_MS)
                    if (wrote <= 0) {
                        // Out of paper or its lid open: a printer stops taking bytes and says nothing.
                        invoke.reject("the printer stopped taking the slip after $sent of ${bytes.size} bytes: is it out of paper?")
                        return@Thread
                    }
                    sent += wrote
                }
                // It reports nothing back on this endpoint, so the paper's state is not known.
                invoke.resolve(JSObject().apply { put("paper", "unknown") })
            } catch (ex: Exception) {
                invoke.reject(ex.message ?: "could not print")
            } finally {
                try {
                    connection.releaseInterface(face)
                } catch (_: Exception) {
                }
                connection.close()
            }
        }.start()
    }

    /**
     * Ask for permission, and open when it is granted.
     */
    private fun askThenOpen(device: UsbDevice, invoke: Invoke) = askThen(device, invoke) { handOver(device, invoke) }

    /**
     * Ask for permission to a device, and go on when it is granted.
     *
     * The receiver unregisters itself: a permission dialogue is answered once, and one left
     * registered would catch the answer to somebody else's later request.
     */
    private fun askThen(device: UsbDevice, invoke: Invoke, granted: () -> Unit) {
        val receiver = object : BroadcastReceiver() {
            override fun onReceive(context: Context, intent: Intent) {
                if (intent.action != ACTION_PERMISSION) return
                try {
                    activity.unregisterReceiver(this)
                } catch (_: IllegalArgumentException) {
                    // Already gone. Nothing to undo.
                }
                val allowed = intent.getBooleanExtra(UsbManager.EXTRA_PERMISSION_GRANTED, false)
                if (!allowed) {
                    // The exact words the Rust side looks for to tell a refusal — which is
                    // a person's decision and not a fault — from a real failure.
                    invoke.reject("permission was refused")
                    return
                }
                granted()
            }
        }

        val filter = IntentFilter(ACTION_PERMISSION)
        // Android 13 made the export flag compulsory. Not exported: the only sender that
        // should reach this receiver is the system, answering the request below.
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            activity.registerReceiver(receiver, filter, Context.RECEIVER_NOT_EXPORTED)
        } else {
            @Suppress("UnspecifiedRegisterReceiverFlag")
            activity.registerReceiver(receiver, filter)
        }

        // Mutable because the system fills in which device was granted. An immutable one is
        // rejected outright from Android 12, and the failure looks like a dialogue that
        // never appears.
        val flags = PendingIntent.FLAG_UPDATE_CURRENT or
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) PendingIntent.FLAG_MUTABLE else 0
        val permissionIntent = PendingIntent.getBroadcast(
            activity,
            0,
            Intent(ACTION_PERMISSION).setPackage(activity.packageName),
            flags,
        )
        usbManager.requestPermission(device, permissionIntent)
    }

    /**
     * Open the device and pass down a descriptor.
     *
     * A *duplicate*, detached so the receiver owns it: the connection stays in [connections]
     * and keeps the interface claimed, while the Rust side is free to close what it was
     * given whenever its transport ends.
     */
    private fun handOver(device: UsbDevice, invoke: Invoke) {
        val connection = usbManager.openDevice(device)
        if (connection == null) {
            invoke.reject("the station is plugged in but would not open")
            return
        }
        try {
            // `fileDescriptor` here is a raw int, not a `java.io.FileDescriptor`, so this is
            // `fromFd` rather than `dup`. Both duplicate — `fromFd` documents that it holds
            // a dup and that the original is still the caller's to close, which is exactly
            // the arrangement wanted: `connection` keeps its own and stays in [connections].
            // `adoptFd` would take ownership of the connection's fd instead, and closing the
            // transport would then pull the device out from under a connection still
            // believed to be open.
            val duplicate = ParcelFileDescriptor.fromFd(connection.fileDescriptor)
            connections.put(device.deviceName, connection)?.close()
            invoke.resolve(JSObject().apply { put("fd", duplicate.detachFd()) })
        } catch (ex: Exception) {
            connection.close()
            invoke.reject(ex.message ?: "could not duplicate the station's descriptor")
        }
    }

    /**
     * A station, rather than any other Silicon Labs adapter.
     *
     * The vendor id alone would match every CP210x cable; the pair is SPORTident's.
     */
    private fun isAStation(device: UsbDevice): Boolean =
        device.vendorId == VENDOR_ID && (device.productId == PRODUCT_ID || device.productId in HID_PRODUCT_IDS)

    /**
     * The station's serial number, when the platform will say.
     *
     * Reading it needs permission on Android 10 and later, so it is absent until the user
     * has agreed — hence the catch rather than a version check: the answer is the same
     * either way and the screen has the product name to fall back on.
     */
    private fun serialOf(device: UsbDevice): String? =
        try {
            device.serialNumber
        } catch (_: SecurityException) {
            null
        }
}
