package hu.dornyayse.btprint

import android.Manifest
import android.app.Activity
import android.bluetooth.BluetoothAdapter
import android.bluetooth.BluetoothDevice
import android.bluetooth.BluetoothManager
import android.bluetooth.BluetoothSocket
import android.content.Context
import android.os.Build
import android.util.Base64
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.Permission
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSArray
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import java.util.UUID

/**
 * A slip printer on the end of a Bluetooth serial link.
 *
 * # Why this is not Android's printing
 *
 * Android's print framework goes through a system dialogue — printer, copies, paper size —
 * every time, with no way for an ordinary app to skip it. That is right for printing a
 * document and wrong for a finish tent, where a slip has to come out the moment a card is
 * read and nobody is holding the phone. It is also unavailable to us anyway: the app's page
 * runs in a WebView, where `window.print()` is a no-op that neither prints nor fails.
 *
 * A 58mm thermal printer sidesteps all of it. It advertises the Serial Port Profile and
 * nothing else, so "printing" is opening an RFCOMM socket and writing ESC/POS bytes. No
 * dialogue, no driver, no framework — and the same bytes work from a laptop, where the same
 * printer appears as a COM port.
 *
 * # What this class does and does not do
 *
 * It moves bytes. Every decision about *what* to print — the layout, the code page, how a
 * competitor's name is encoded — is made above this, in one place, and tested there. This is
 * deliberately the same split as the USB station plugin: the platform boundary is as thin as
 * it can be, so the part that decides whether a slip is correct is not spread across two
 * languages.
 *
 * # One connection per job
 *
 * Connect, write, close. A held socket looks more efficient and is worse here: these
 * printers sleep, drop the link when they do, and give no indication until a write fails —
 * so a connection kept between slips is a connection that is usually stale by the time it
 * matters. Reconnecting costs a second or so, which at a finish is nothing.
 */

@InvokeArg
class PrintArgs {
    /** The printer's Bluetooth address, from [BtPrintPlugin.listPrinters]. */
    lateinit var address: String

    /** The bytes to send, base64 — ESC/POS, already encoded for whatever code page it is in. */
    lateinit var data: String
}

@InvokeArg
class ScanArgs {
    var seconds: Int = 5
}

@TauriPlugin(
    permissions = [
        Permission(strings = [Manifest.permission.BLUETOOTH_CONNECT], alias = "bluetooth"),
        // Searching for BLE printers: scan as well as connect from Android 12, location before.
        Permission(strings = [Manifest.permission.BLUETOOTH_SCAN, Manifest.permission.BLUETOOTH_CONNECT], alias = "bleScan"),
        Permission(strings = [Manifest.permission.ACCESS_FINE_LOCATION], alias = "location"),
    ]
)
class BtPrintPlugin(private val activity: Activity) : Plugin(activity) {

    companion object {
        /**
         * The Serial Port Profile. Every one of these printers advertises this and nothing
         * else, which is also how [listPrinters] tells one from a pair of headphones.
         */
        private val SPP: UUID = UUID.fromString("00001101-0000-1000-8000-00805F9B34FB")

        /** Long enough for a printer that was asleep, short enough not to hang a finish. */
        private const val WRITE_CHUNK = 512

        /**
         * How long to hold the link open after the last byte, per byte sent.
         *
         * **This is what stops the slip losing its last centimetre.** Writing to a Bluetooth
         * socket hands bytes to the platform's stack and returns; the printer has not got them
         * yet, and `flush()` on Android's Bluetooth stream is documented as doing nothing at
         * all. Closing the socket then tears the RFCOMM channel down and takes whatever is
         * still queued with it — so the end of the slip, which is the cut and the lines just
         * above it, never arrives. Windows never showed it because there the spooler owns the
         * job and the port outlives this code.
         *
         * A millisecond a byte is about 9600 baud, which is what these printers run at
         * internally whatever the link negotiates. It is an estimate, and it is meant to be a
         * generous one: the cost of waiting too long is a second at a finish, and the cost of
         * not waiting long enough is a slip somebody has to reprint.
         */
        private const val SETTLE_MS_PER_BYTE = 1L

        /** Enough for a short slip, where the per-byte estimate is smaller than the tail. */
        private const val SETTLE_FLOOR_MS = 500L

        /** Nothing legitimate is this big; past here something else is wrong. */
        private const val SETTLE_CAP_MS = 5_000L

        /**
         * How long a printer has to answer a status request (ESC/POS `DLE EOT n`). A printer
         * that does not answer is not refused — plenty of cheap ones never do — it is simply a
         * printer whose paper is unknown.
         */
        private const val STATUS_TIMEOUT_MS = 500L

        /** Bluetooth's major class "imaging" with its printer bit: what a printer says it is. */
        private const val PRINTER_CLASS = 0x0680
    }

    private val ble = BleWriter(activity)

    private fun mayScan(): Boolean =
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            getPermissionState("bleScan") == app.tauri.PermissionState.GRANTED
        } else {
            getPermissionState("location") == app.tauri.PermissionState.GRANTED
        }

    /** Every Bluetooth LE device nearby, printers first — for choosing a BLE printer by hand. */
    @Command
    fun scanBle(invoke: Invoke) {
        if (!mayScan()) {
            requestPermissionForAlias(if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) "bleScan" else "location", invoke, "scanBleAfterPermission")
            return
        }
        doScanBle(invoke)
    }

    @app.tauri.annotation.PermissionCallback
    fun scanBleAfterPermission(invoke: Invoke) {
        if (!mayScan()) {
            invoke.reject("permission to use Bluetooth was refused")
            return
        }
        doScanBle(invoke)
    }

    private fun doScanBle(invoke: Invoke) {
        Thread {
            try {
                val args = invoke.parseArgs(ScanArgs::class.java)
                val adapter = adapter ?: return@Thread invoke.reject("this device has no Bluetooth")
                if (!adapter.isEnabled) return@Thread invoke.reject("Bluetooth is switched off")
                val devices = JSArray()
                for (found in ble.scan(adapter, args.seconds)) {
                    devices.put(JSObject().apply {
                        put("address", found.address)
                        put("name", found.name)
                        found.rssi?.let { put("rssi", it) }
                        put("printer", found.printer)
                        put("connected", found.connected)
                    })
                }
                invoke.resolve(JSObject().apply { put("devices", devices) })
            } catch (ex: SecurityException) {
                invoke.reject("permission to use Bluetooth was refused")
            } catch (ex: Exception) {
                invoke.reject(ex.message ?: "could not search for Bluetooth devices")
            }
        }.start()
    }

    /** Sends a slip to a BLE printer chosen from [scanBle]; no pairing, no paper state. */
    @Command
    fun printBle(invoke: Invoke) {
        if (!hasPermission()) {
            requestPermissionForAlias("bluetooth", invoke, "printBleAfterPermission")
            return
        }
        doPrintBle(invoke)
    }

    @app.tauri.annotation.PermissionCallback
    fun printBleAfterPermission(invoke: Invoke) {
        if (!hasPermission()) {
            invoke.reject("permission to use Bluetooth was refused")
            return
        }
        doPrintBle(invoke)
    }

    private fun doPrintBle(invoke: Invoke) {
        Thread {
            try {
                val args = invoke.parseArgs(PrintArgs::class.java)
                val adapter = adapter ?: return@Thread invoke.reject("this device has no Bluetooth")
                if (!adapter.isEnabled) return@Thread invoke.reject("Bluetooth is switched off")
                val bytes = Base64.decode(args.data, Base64.DEFAULT)
                ble.print(adapter, args.address, bytes)
                invoke.resolve(JSObject().apply {
                    put("sent", bytes.size)
                    put("paper", "unknown")
                })
            } catch (ex: SecurityException) {
                invoke.reject("permission to use Bluetooth was refused")
            } catch (ex: Exception) {
                invoke.reject(ex.message ?: "could not print")
            }
        }.start()
    }

    private val adapter: BluetoothAdapter?
        get() = (activity.getSystemService(Context.BLUETOOTH_SERVICE) as? BluetoothManager)?.adapter

    /**
     * Printers this phone has been paired with.
     *
     * **Bonded devices only, and no scanning.** Pairing is something somebody does once, in
     * the system settings, where the PIN prompt belongs; a discovery scan here would be a
     * second way to do it that works less well and needs location permission. If it is not
     * in this list, it has not been paired, and the answer is Settings rather than a button.
     */
    @Command
    fun listPrinters(invoke: Invoke) {
        if (!hasPermission()) {
            requestPermissionForAlias("bluetooth", invoke, "listAfterPermission")
            return
        }
        respondWithPrinters(invoke)
    }

    /** Continues [listPrinters] once the user has answered the permission dialogue. */
    @app.tauri.annotation.PermissionCallback
    fun listAfterPermission(invoke: Invoke) {
        if (!hasPermission()) {
            invoke.reject("permission to use Bluetooth was refused")
            return
        }
        respondWithPrinters(invoke)
    }

    private fun respondWithPrinters(invoke: Invoke) {
        try {
            val adapter = adapter
            if (adapter == null) {
                invoke.reject("this device has no Bluetooth")
                return
            }
            if (!adapter.isEnabled) {
                invoke.reject("Bluetooth is switched off")
                return
            }
            val printers = JSArray()
            // A SPORTident printer first, then whatever calls itself a printer, then any other
            // serial device: the list is short, and the right one should be at the top.
            val ranked = adapter.bondedDevices.orEmpty()
                .filter { speaksSerial(it) }
                .sortedBy { rank(it) }
            for (device in ranked) {
                printers.put(
                    JSObject().apply {
                        put("address", device.address)
                        put("name", device.name ?: device.address)
                        put("sportident", rank(device) == 0)
                    }
                )
            }
            invoke.resolve(JSObject().apply { put("printers", printers) })
        } catch (ex: SecurityException) {
            invoke.reject("permission to use Bluetooth was refused")
        } catch (ex: Exception) {
            invoke.reject(ex.message ?: "could not list paired devices")
        }
    }

    /**
     * Send bytes to a printer.
     *
     * Resolves once the bytes have been written **and the link has been held open long
     * enough for them to arrive** — still not the same as the paper coming out, since a
     * thermal head is slower than the link and reports nothing back on a plain SPP socket.
     *
     * This used to resolve the moment the last byte was handed to the socket, on the reasoning
     * that there was nothing further to wait for. There was: the close that followed threw
     * away whatever the stack had not yet pushed, and the slip lost its last centimetre —
     * on Android alone, because on Windows the spooler owns the job.
     */
    @Command
    fun printBytes(invoke: Invoke) {
        if (!hasPermission()) {
            requestPermissionForAlias("bluetooth", invoke, "printAfterPermission")
            return
        }
        write(invoke)
    }

    /** Continues [printBytes] once the user has answered the permission dialogue. */
    @app.tauri.annotation.PermissionCallback
    fun printAfterPermission(invoke: Invoke) {
        if (!hasPermission()) {
            invoke.reject("permission to use Bluetooth was refused")
            return
        }
        write(invoke)
    }

    /**
     * Connect, write, wait, close — **on a thread of its own**.
     *
     * Connecting to a printer that was asleep takes a second or more and the settle below adds
     * as much again, and all of it used to happen on the thread the WebView calls in on. A
     * slow printer was therefore a frozen interface at the exact moment somebody is reading a
     * card, and a printer that had wandered out of range was Android's watchdog killing the
     * application. Nothing here touches a view, and `Invoke` may be answered from any thread.
     */
    private fun write(invoke: Invoke) {
        Thread {
            var socket: BluetoothSocket? = null
            try {
                val args = invoke.parseArgs(PrintArgs::class.java)
                val adapter = this@BtPrintPlugin.adapter
                if (adapter == null) {
                    invoke.reject("this device has no Bluetooth")
                    return@Thread
                }
                if (!adapter.isEnabled) {
                    invoke.reject("Bluetooth is switched off")
                    return@Thread
                }
                val device = adapter.getRemoteDevice(args.address)
                val bytes = Base64.decode(args.data, Base64.DEFAULT)

                // Discovery is expensive and slows a connection down markedly; it is not
                // running here, but the platform documents cancelling it before connecting and
                // the cost of being wrong is a connect that takes ten seconds instead of one.
                try {
                    adapter.cancelDiscovery()
                } catch (_: SecurityException) {
                }

                socket = device.createRfcommSocketToServiceRecord(SPP)
                socket.connect()
                val out = socket.outputStream

                // Before the slip: a printer with no paper takes the bytes and prints nothing,
                // and the runner walks off thinking there was nothing to print.
                val before = paperState(socket)
                if (before == "out") {
                    invoke.reject("the printer is out of paper")
                    return@Thread
                }
                if (status(socket, 1)?.let { it and 0x08 != 0 } == true) {
                    invoke.reject("the printer is offline: its cover is open or it has an error")
                    return@Thread
                }
                // In chunks: RFCOMM has a modest MTU and some of these printers drop the tail
                // of a large single write rather than blocking, which shows up as a slip
                // missing its last two lines and nothing else.
                //
                // No `flush()` between them. Android's Bluetooth output stream implements it
                // as nothing at all, so the call said "the printer has these now" while
                // meaning nothing — which is most of why the slip below it was believed to be
                // complete.
                var offset = 0
                while (offset < bytes.size) {
                    val n = minOf(WRITE_CHUNK, bytes.size - offset)
                    out.write(bytes, offset, n)
                    offset += n
                }

                // The link stays up while the stack drains into the printer. See
                // [SETTLE_MS_PER_BYTE]: closing here is what cost the end of every slip on
                // Android, and it is the whole of the difference from Windows.
                Thread.sleep(settleFor(bytes.size))

                // And after: paper that ran out mid-slip is a slip with its end missing.
                val after = paperState(socket)
                if (after == "out" && before != "unknown") {
                    invoke.reject("the printer ran out of paper during the slip")
                    return@Thread
                }

                invoke.resolve(JSObject().apply {
                    put("sent", bytes.size)
                    put("paper", after)
                })
            } catch (ex: SecurityException) {
                invoke.reject("permission to use Bluetooth was refused")
            } catch (ex: Exception) {
                invoke.reject(ex.message ?: "could not print")
            } finally {
                try {
                    socket?.close()
                } catch (_: Exception) {
                }
            }
        }.start()
    }

    /**
     * One ESC/POS real-time status byte (`DLE EOT n`), or null when the printer does not answer
     * in time or answers with something that is not a status byte. Every status byte has the
     * same fixed bits (bit 1 and bit 4 set, bits 0 and 7 clear), which is what tells an answer
     * apart from a printer echoing or chattering.
     */
    private fun status(socket: BluetoothSocket, n: Int): Int? {
        val input = socket.inputStream
        while (input.available() > 0) input.read()
        socket.outputStream.write(byteArrayOf(0x10, 0x04, n.toByte()))
        val deadline = System.currentTimeMillis() + STATUS_TIMEOUT_MS
        while (System.currentTimeMillis() < deadline) {
            if (input.available() > 0) {
                val b = input.read()
                return if (b >= 0 && (b and 0x93) == 0x12) b else null
            }
            Thread.sleep(20)
        }
        return null
    }

    /** `"ok"`, `"low"` (the near-end sensor), `"out"`, or `"unknown"` when the printer will not say. */
    private fun paperState(socket: BluetoothSocket): String {
        val b = status(socket, 4) ?: return "unknown"
        return when {
            b and 0x60 != 0 -> "out"
            b and 0x0C != 0 -> "low"
            else -> "ok"
        }
    }

    /** 0 a SPORTident printer, 1 a device whose Bluetooth class is a printer, 2 anything else. */
    private fun rank(device: BluetoothDevice): Int {
        val name = try { device.name.orEmpty().lowercase() } catch (_: SecurityException) { "" }
        if (name.contains("sportident") || name.startsWith("si-printer") || name.startsWith("si printer")) return 0
        val printerClass = try { device.bluetoothClass?.deviceClass == PRINTER_CLASS } catch (_: SecurityException) { false }
        return if (printerClass) 1 else 2
    }

    /** How long to hold the link open for a payload of this size. */
    private fun settleFor(size: Int): Long =
        minOf(SETTLE_CAP_MS, maxOf(SETTLE_FLOOR_MS, size * SETTLE_MS_PER_BYTE))

    /**
     * Whether this build needs the runtime permission and has it.
     *
     * `BLUETOOTH_CONNECT` arrived in Android 12; before that the manifest permissions were
     * granted at install and there is nothing to ask for.
     */
    private fun hasPermission(): Boolean {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.S) return true
        return getPermissionState("bluetooth") == app.tauri.PermissionState.GRANTED
    }

    /**
     * Whether a paired device looks like something that speaks serial.
     *
     * By its advertised profiles rather than its name: "BlueTooth Printer" is what this one
     * happens to be called, and the next one will be called something else. A watch or a
     * pair of earbuds advertises several profiles and is filtered out by not having this one
     * — though anything that *does* speak SPP will be listed, because from here a serial
     * link is a serial link and only the person plugging things in knows which is the
     * printer.
     */
    private fun speaksSerial(device: BluetoothDevice): Boolean =
        try {
            device.uuids?.any { it.uuid == SPP } ?: false
        } catch (_: SecurityException) {
            false
        }
}
