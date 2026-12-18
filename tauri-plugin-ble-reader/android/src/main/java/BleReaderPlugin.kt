package hu.dornyayse.blereader

import android.Manifest
import android.annotation.SuppressLint
import android.app.Activity
import android.bluetooth.BluetoothDevice
import android.bluetooth.BluetoothGatt
import android.bluetooth.BluetoothGattCallback
import android.bluetooth.BluetoothGattCharacteristic
import android.bluetooth.BluetoothGattDescriptor
import android.bluetooth.BluetoothManager
import android.bluetooth.BluetoothProfile
import android.bluetooth.le.ScanCallback
import android.bluetooth.le.ScanFilter
import android.bluetooth.le.ScanResult
import android.bluetooth.le.ScanSettings
import android.content.Context
import android.os.Build
import android.os.ParcelUuid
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
import java.util.concurrent.ConcurrentLinkedQueue
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

/**
 * A SPORTident Reader BT over Bluetooth Low Energy, for `steel_event`'s station host — which
 * does the protocol (`steel_si::reader_bt::session`) and calls in here for the radio only:
 * find readers, connect, write a request, hand over what was notified.
 *
 * Android's GATT runs **one operation at a time**: a second write, read or descriptor write
 * issued before the first one's callback is dropped. So every operation here waits for its own
 * callback before the next starts, and they are all made on the caller's thread, which is a
 * blocking call from Rust and never the interface's.
 *
 * Notifications are queued and collected by [poll]: the Rust side asks every few tens of
 * milliseconds rather than being called back, which keeps the plugin a plain request/answer
 * bridge like the others.
 */
@InvokeArg
class ScanArgs {
    var seconds: Int = 8
}

@InvokeArg
class DeviceArgs {
    lateinit var address: String
}

@InvokeArg
class WriteArgs {
    lateinit var address: String
    lateinit var characteristic: String
    /** The bytes, base64. */
    lateinit var data: String
}

@TauriPlugin(
    permissions = [
        Permission(
            strings = [Manifest.permission.BLUETOOTH_SCAN, Manifest.permission.BLUETOOTH_CONNECT],
            alias = "bluetooth",
        ),
        Permission(strings = [Manifest.permission.ACCESS_FINE_LOCATION], alias = "location"),
    ]
)
class BleReaderPlugin(private val activity: Activity) : Plugin(activity) {

    companion object {
        /** The settings service: the one UUID a Reader BT advertises. */
        private val PRIMARY: UUID = UUID.fromString("bd510001-6aec-4628-a146-f3e95bc49e62")
        private val CCCD: UUID = UUID.fromString("00002902-0000-1000-8000-00805f9b34fb")
        private const val OPERATION_TIMEOUT_S = 5L
        private const val NAME_PREFIX = "Reader BT"
    }

    private val manager get() = activity.getSystemService(Context.BLUETOOTH_SERVICE) as BluetoothManager?

    /** One connected reader. */
    private class Connection(val gatt: BluetoothGatt) {
        val notifications = ConcurrentLinkedQueue<Pair<String, ByteArray>>()
        @Volatile var connected = true
        @Volatile var pending: CountDownLatch? = null
        @Volatile var lastStatus = BluetoothGatt.GATT_SUCCESS
    }

    private val connections = HashMap<String, Connection>()

    private fun permissionsHeld(): Boolean =
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            getPermissionState("bluetooth") == app.tauri.PermissionState.GRANTED
        } else {
            getPermissionState("location") == app.tauri.PermissionState.GRANTED
        }

    private fun askFor(invoke: Invoke, then: String) {
        val alias = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) "bluetooth" else "location"
        requestPermissionForAlias(alias, invoke, then)
    }

    @Command
    fun scan(invoke: Invoke) {
        if (!permissionsHeld()) return askFor(invoke, "scanAfterPermission")
        doScan(invoke)
    }

    @app.tauri.annotation.PermissionCallback
    fun scanAfterPermission(invoke: Invoke) {
        if (!permissionsHeld()) return invoke.reject("permission to use Bluetooth was refused")
        doScan(invoke)
    }

    @SuppressLint("MissingPermission")
    private fun doScan(invoke: Invoke) {
        Thread {
            try {
                val args = invoke.parseArgs(ScanArgs::class.java)
                val adapter = manager?.adapter ?: return@Thread invoke.reject("this device has no Bluetooth")
                if (!adapter.isEnabled) return@Thread invoke.reject("Bluetooth is switched off")
                val scanner = adapter.bluetoothLeScanner ?: return@Thread invoke.reject("Bluetooth is switched off")
                val found = LinkedHashMap<String, String>()
                val callback = object : ScanCallback() {
                    override fun onScanResult(callbackType: Int, result: ScanResult) {
                        val name = result.scanRecord?.deviceName ?: result.device.name ?: ""
                        val offers = result.scanRecord?.serviceUuids?.contains(ParcelUuid(PRIMARY)) == true
                        if (offers || name.startsWith(NAME_PREFIX)) {
                            synchronized(found) { found[result.device.address] = name }
                        }
                    }
                }
                val settings = ScanSettings.Builder().setScanMode(ScanSettings.SCAN_MODE_LOW_LATENCY).build()
                // No service filter: some phones drop a filtered scan's results for a device
                // that puts its UUID in the scan response; the name and UUID are checked above.
                scanner.startScan(listOf<ScanFilter>(), settings, callback)
                Thread.sleep(args.seconds.coerceIn(2, 20) * 1000L)
                scanner.stopScan(callback)
                val readers = JSArray()
                synchronized(found) {
                    for ((address, name) in found) {
                        readers.put(JSObject().apply {
                            put("address", address)
                            put("name", name.ifEmpty { NAME_PREFIX })
                        })
                    }
                }
                invoke.resolve(JSObject().apply { put("readers", readers) })
            } catch (ex: SecurityException) {
                invoke.reject("permission to use Bluetooth was refused")
            } catch (ex: Exception) {
                invoke.reject(ex.message ?: "could not scan")
            }
        }.start()
    }

    /** Waits for the operation whose latch is set; false on timeout or failure. */
    private fun await(connection: Connection, latch: CountDownLatch): Boolean =
        latch.await(OPERATION_TIMEOUT_S, TimeUnit.SECONDS) && connection.lastStatus == BluetoothGatt.GATT_SUCCESS

    @Command
    fun connect(invoke: Invoke) {
        if (!permissionsHeld()) return askFor(invoke, "connectAfterPermission")
        doConnect(invoke)
    }

    @app.tauri.annotation.PermissionCallback
    fun connectAfterPermission(invoke: Invoke) {
        if (!permissionsHeld()) return invoke.reject("permission to use Bluetooth was refused")
        doConnect(invoke)
    }

    @SuppressLint("MissingPermission")
    private fun doConnect(invoke: Invoke) {
        Thread {
            try {
                val args = invoke.parseArgs(DeviceArgs::class.java)
                val adapter = manager?.adapter ?: return@Thread invoke.reject("this device has no Bluetooth")
                val device: BluetoothDevice = adapter.getRemoteDevice(args.address)
                var connection: Connection? = null
                val connected = CountDownLatch(1)
                val discovered = CountDownLatch(1)
                val callback = object : BluetoothGattCallback() {
                    override fun onConnectionStateChange(gatt: BluetoothGatt, status: Int, newState: Int) {
                        if (newState == BluetoothProfile.STATE_CONNECTED) {
                            connected.countDown()
                        } else if (newState == BluetoothProfile.STATE_DISCONNECTED) {
                            connection?.connected = false
                            connection?.pending?.countDown()
                            connected.countDown()
                            gatt.close()
                        }
                    }

                    override fun onServicesDiscovered(gatt: BluetoothGatt, status: Int) {
                        discovered.countDown()
                    }

                    override fun onDescriptorWrite(gatt: BluetoothGatt, d: BluetoothGattDescriptor, status: Int) {
                        connection?.lastStatus = status
                        connection?.pending?.countDown()
                    }

                    override fun onCharacteristicWrite(gatt: BluetoothGatt, c: BluetoothGattCharacteristic, status: Int) {
                        connection?.lastStatus = status
                        connection?.pending?.countDown()
                    }

                    override fun onMtuChanged(gatt: BluetoothGatt, mtu: Int, status: Int) {
                        connection?.pending?.countDown()
                    }

                    @Deprecated("Android before 13")
                    override fun onCharacteristicChanged(gatt: BluetoothGatt, c: BluetoothGattCharacteristic) {
                        @Suppress("DEPRECATION")
                        connection?.notifications?.add(c.uuid.toString() to (c.value ?: ByteArray(0)))
                    }

                    override fun onCharacteristicChanged(gatt: BluetoothGatt, c: BluetoothGattCharacteristic, value: ByteArray) {
                        connection?.notifications?.add(c.uuid.toString() to value)
                    }
                }
                val gatt = device.connectGatt(activity, false, callback, BluetoothDevice.TRANSPORT_LE)
                    ?: return@Thread invoke.reject("the Reader BT did not accept a connection")
                connection = Connection(gatt)
                if (!connected.await(15, TimeUnit.SECONDS) || !connection.connected) {
                    gatt.close()
                    return@Thread invoke.reject("the Reader BT did not accept a connection")
                }
                // A larger MTU keeps readouts in fewer segments; refusal is not fatal.
                connection.pending = CountDownLatch(1)
                if (gatt.requestMtu(517)) connection.pending?.await(OPERATION_TIMEOUT_S, TimeUnit.SECONDS)
                if (!gatt.discoverServices() || !discovered.await(15, TimeUnit.SECONDS)) {
                    gatt.disconnect()
                    return@Thread invoke.reject("the Reader BT's services could not be read")
                }
                // Notifications on, one characteristic at a time.
                for (service in gatt.services) {
                    for (c in service.characteristics) {
                        if (c.properties and BluetoothGattCharacteristic.PROPERTY_NOTIFY == 0) continue
                        gatt.setCharacteristicNotification(c, true)
                        val cccd = c.getDescriptor(CCCD) ?: continue
                        connection.pending = CountDownLatch(1)
                        val started = if (Build.VERSION.SDK_INT >= 33) {
                            gatt.writeDescriptor(cccd, BluetoothGattDescriptor.ENABLE_NOTIFICATION_VALUE) == BluetoothGatt.GATT_SUCCESS
                        } else {
                            @Suppress("DEPRECATION")
                            cccd.value = BluetoothGattDescriptor.ENABLE_NOTIFICATION_VALUE
                            @Suppress("DEPRECATION")
                            gatt.writeDescriptor(cccd)
                        }
                        if (started) await(connection, connection.pending!!)
                    }
                }
                synchronized(connections) { connections[args.address] = connection }
                invoke.resolve(JSObject())
            } catch (ex: SecurityException) {
                invoke.reject("permission to use Bluetooth was refused")
            } catch (ex: Exception) {
                invoke.reject(ex.message ?: "could not connect")
            }
        }.start()
    }

    private fun connectionFor(address: String): Connection? = synchronized(connections) { connections[address] }

    /** Writes one request, with response, and waits for it — on a thread of its own. */
    @SuppressLint("MissingPermission")
    @Command
    fun write(invoke: Invoke) {
        Thread { doWrite(invoke) }.start()
    }

    @SuppressLint("MissingPermission")
    private fun doWrite(invoke: Invoke) {
        try {
            val args = invoke.parseArgs(WriteArgs::class.java)
            val connection = connectionFor(args.address) ?: return invoke.reject("the Reader BT is not connected")
            val uuid = UUID.fromString(args.characteristic)
            val c = connection.gatt.services.flatMap { it.characteristics }.firstOrNull { it.uuid == uuid }
                ?: return invoke.reject("the Reader BT has no characteristic ${args.characteristic}")
            val bytes = Base64.decode(args.data, Base64.DEFAULT)
            connection.pending = CountDownLatch(1)
            val started = if (Build.VERSION.SDK_INT >= 33) {
                connection.gatt.writeCharacteristic(c, bytes, BluetoothGattCharacteristic.WRITE_TYPE_DEFAULT) == BluetoothGatt.GATT_SUCCESS
            } else {
                @Suppress("DEPRECATION")
                c.writeType = BluetoothGattCharacteristic.WRITE_TYPE_DEFAULT
                @Suppress("DEPRECATION")
                c.value = bytes
                @Suppress("DEPRECATION")
                connection.gatt.writeCharacteristic(c)
            }
            if (!started || !await(connection, connection.pending!!)) {
                return invoke.reject("the Reader BT did not take the request")
            }
            invoke.resolve(JSObject())
        } catch (ex: SecurityException) {
            invoke.reject("permission to use Bluetooth was refused")
        } catch (ex: Exception) {
            invoke.reject(ex.message ?: "could not write")
        }
    }

    /** What was notified since the last call, and whether the reader is still there. */
    @Command
    fun poll(invoke: Invoke) {
        val args = invoke.parseArgs(DeviceArgs::class.java)
        val connection = connectionFor(args.address)
        val notes = JSArray()
        if (connection != null) {
            while (true) {
                val (uuid, value) = connection.notifications.poll() ?: break
                notes.put(JSObject().apply {
                    put("characteristic", uuid)
                    put("data", Base64.encodeToString(value, Base64.NO_WRAP))
                })
            }
        }
        invoke.resolve(JSObject().apply {
            put("connected", connection?.connected == true)
            put("notifications", notes)
        })
    }

    @SuppressLint("MissingPermission")
    @Command
    fun disconnect(invoke: Invoke) {
        val args = invoke.parseArgs(DeviceArgs::class.java)
        val connection = synchronized(connections) { connections.remove(args.address) }
        try {
            connection?.gatt?.disconnect()
        } catch (_: SecurityException) {
        }
        invoke.resolve(JSObject())
    }
}
