package hu.dornyayse.btprint

import android.annotation.SuppressLint
import android.app.Activity
import android.bluetooth.BluetoothAdapter
import android.bluetooth.BluetoothDevice
import android.bluetooth.BluetoothGatt
import android.bluetooth.BluetoothGattCallback
import android.bluetooth.BluetoothGattCharacteristic
import android.bluetooth.BluetoothProfile
import android.bluetooth.le.ScanCallback
import android.bluetooth.le.ScanFilter
import android.bluetooth.le.ScanResult
import android.bluetooth.le.ScanSettings
import android.os.Build
import android.os.ParcelUuid
import java.util.UUID
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

/**
 * A thermal printer over Bluetooth **Low Energy** — the PT-210 and kin, which need no pairing —
 * beside [BtPrintPlugin]'s classic serial link. The bytes are the frontend's ESC/POS; this is
 * the radio, following the desktop's `steel_app/src/ble_printer.rs` and the browser's
 * `webBlePrinter.ts`: the same services, the same characteristic choice.
 *
 * Android's GATT runs one operation at a time, so every write waits for its own callback
 * before the next, with a limit, on the caller's thread — never the interface's.
 */
@SuppressLint("MissingPermission")
internal class BleWriter(private val activity: Activity) {

    companion object {
        /** Services BLE thermal printers put their write characteristic in, in order. */
        val SERVICES: List<UUID> = listOf(
            "000018f0-0000-1000-8000-00805f9b34fb",
            "e7810a71-73ae-499d-8c15-faa9aef0c3f2",
            "49535343-fe7d-4ae5-8fa9-9fafd205e455",
            "0000ff00-0000-1000-8000-00805f9b34fb",
            "0000ffe0-0000-1000-8000-00805f9b34fb",
            "6e400001-b5a3-f393-e0a9-e50e24dcca9e",
        ).map(UUID::fromString)

        private val NAME_HINTS = listOf("print", "pt-2", "pt2", "mpt", "pos", "goojprt", "xp-", "mtp", "rpp")
        private const val STEP_S = 10L
        /** Bytes per write before the MTU is known: every BLE link carries this. */
        private const val SMALL = 20
        private const val PAUSE_MS = 8L
        /**
         * How long a connection is kept after the last slip. A BLE printer advertises only
         * while nothing is connected, so one held for ever hides it from every other phone,
         * browser and search — but reconnecting costs seconds a finish feels, and at a race
         * slips come minutes apart. A quarter of an hour covers a race's gaps.
         */
        private const val IDLE_MS = 15 * 60_000L
    }

    class Found(val address: String, val name: String, val rssi: Int?, val printer: Boolean, val connected: Boolean = false)

    private val idle = java.util.Timer("ble-printer-idle", true)
    private val lastSlip = HashMap<String, Long>()
    private val names = HashMap<String, String>()

    /** Every BLE device advertising within [seconds], printers first. */
    fun scan(adapter: BluetoothAdapter, seconds: Int): List<Found> {
        val scanner = adapter.bluetoothLeScanner ?: throw IllegalStateException("Bluetooth is switched off")
        val found = LinkedHashMap<String, Found>()
        val callback = object : ScanCallback() {
            override fun onScanResult(callbackType: Int, result: ScanResult) {
                val name = result.scanRecord?.deviceName ?: try { result.device.name } catch (_: SecurityException) { null } ?: ""
                val services = result.scanRecord?.serviceUuids.orEmpty().map(ParcelUuid::getUuid)
                val lower = name.lowercase()
                val printer = services.any { it in SERVICES } || NAME_HINTS.any { lower.contains(it) }
                synchronized(found) {
                    val before = found[result.device.address]
                    // Keep a name once one arrived: it may come in the scan response only.
                    found[result.device.address] = Found(
                        result.device.address,
                        name.ifEmpty { before?.name ?: "" },
                        result.rssi,
                        printer || before?.printer == true,
                    )
                }
            }
        }
        val settings = ScanSettings.Builder().setScanMode(ScanSettings.SCAN_MODE_LOW_LATENCY).build()
        scanner.startScan(listOf<ScanFilter>(), settings, callback)
        Thread.sleep(seconds.coerceIn(2, 20) * 1000L)
        scanner.stopScan(callback)
        val all = synchronized(found) { found.values.toMutableList() }
        synchronized(this) {
            for (f in all) if (f.name.isNotEmpty()) names[f.address] = f.name
            // Those this app holds: silent, so the air did not list them.
            for ((address, link) in links) {
                if (link.connected && all.none { it.address == address }) {
                    all.add(Found(address, names[address] ?: "", null, true, true))
                }
            }
        }
        return all.sortedWith(compareBy<Found>({ !it.connected }, { !it.printer }, { it.name.isEmpty() }, { -(it.rssi ?: -999) }))
    }

    /** One connected printer, kept between slips and made again when it dropped. */
    private class Link(val gatt: BluetoothGatt, val target: BluetoothGattCharacteristic, val chunk: Int) {
        @Volatile var connected = true
        @Volatile var pending: CountDownLatch? = null
        @Volatile var status = BluetoothGatt.GATT_SUCCESS
    }

    private val links = HashMap<String, Link>()

    /** Sends a slip; throws with a sentence somebody can act on. */
    @Synchronized
    fun print(adapter: BluetoothAdapter, address: String, bytes: ByteArray) {
        var link = links[address]?.takeIf { it.connected }
        if (link == null) {
            links.remove(address)
            link = connect(adapter, address)
            links[address] = link
        }
        val withResponse = link.target.properties and BluetoothGattCharacteristic.PROPERTY_WRITE != 0
        val type = if (withResponse) BluetoothGattCharacteristic.WRITE_TYPE_DEFAULT else BluetoothGattCharacteristic.WRITE_TYPE_NO_RESPONSE
        var offset = 0
        while (offset < bytes.size) {
            val piece = bytes.copyOfRange(offset, minOf(bytes.size, offset + link.chunk))
            val latch = CountDownLatch(1)
            link.pending = latch
            val started = if (Build.VERSION.SDK_INT >= 33) {
                link.gatt.writeCharacteristic(link.target, piece, type) == BluetoothGatt.GATT_SUCCESS
            } else {
                @Suppress("DEPRECATION")
                link.target.writeType = type
                @Suppress("DEPRECATION")
                link.target.value = piece
                @Suppress("DEPRECATION")
                link.gatt.writeCharacteristic(link.target)
            }
            // Android answers a write without response too, once the stack has taken it.
            if (!started || !latch.await(STEP_S, TimeUnit.SECONDS) || link.status != BluetoothGatt.GATT_SUCCESS || !link.connected) {
                drop(address)
                throw IllegalStateException("the Bluetooth printer did not take the slip")
            }
            if (!withResponse) Thread.sleep(PAUSE_MS)
            offset += piece.size
        }
        releaseWhenIdle(address)
    }

    /** Lets go of [address] after [IDLE_MS] unless another slip went to it meanwhile. */
    private fun releaseWhenIdle(address: String) {
        val slip = (lastSlip[address] ?: 0L) + 1
        lastSlip[address] = slip
        idle.schedule(object : java.util.TimerTask() {
            override fun run() {
                synchronized(this@BleWriter) {
                    if (lastSlip[address] == slip) drop(address)
                }
            }
        }, IDLE_MS)
    }

    private fun drop(address: String) {
        val link = links.remove(address) ?: return
        try {
            link.gatt.disconnect()
            link.gatt.close()
        } catch (_: Exception) {
        }
    }

    private fun connect(adapter: BluetoothAdapter, address: String): Link {
        val device: BluetoothDevice = adapter.getRemoteDevice(address)
        val connected = CountDownLatch(1)
        val discovered = CountDownLatch(1)
        val mtuDone = CountDownLatch(1)
        var mtu = 23
        var link: Link? = null
        val callback = object : BluetoothGattCallback() {
            override fun onConnectionStateChange(gatt: BluetoothGatt, status: Int, newState: Int) {
                if (newState == BluetoothProfile.STATE_CONNECTED) {
                    connected.countDown()
                } else if (newState == BluetoothProfile.STATE_DISCONNECTED) {
                    link?.connected = false
                    link?.pending?.countDown()
                    connected.countDown()
                    gatt.close()
                }
            }

            override fun onMtuChanged(gatt: BluetoothGatt, value: Int, status: Int) {
                if (status == BluetoothGatt.GATT_SUCCESS) mtu = value
                mtuDone.countDown()
            }

            override fun onServicesDiscovered(gatt: BluetoothGatt, status: Int) {
                discovered.countDown()
            }

            override fun onCharacteristicWrite(gatt: BluetoothGatt, c: BluetoothGattCharacteristic, status: Int) {
                link?.status = status
                link?.pending?.countDown()
            }
        }
        val gatt = device.connectGatt(activity, false, callback, BluetoothDevice.TRANSPORT_LE)
            ?: throw IllegalStateException("the printer did not accept a connection")
        if (!connected.await(15, TimeUnit.SECONDS)) {
            gatt.close()
            throw IllegalStateException("the printer did not accept a connection: is it switched on?")
        }
        // A larger MTU means fewer writes; a printer that refuses keeps the default.
        if (gatt.requestMtu(185)) mtuDone.await(STEP_S, TimeUnit.SECONDS)
        if (!gatt.discoverServices() || !discovered.await(15, TimeUnit.SECONDS)) {
            gatt.disconnect()
            throw IllegalStateException("the printer's services could not be read")
        }
        val writable = BluetoothGattCharacteristic.PROPERTY_WRITE or BluetoothGattCharacteristic.PROPERTY_WRITE_NO_RESPONSE
        for (uuid in SERVICES) {
            val target = gatt.getService(uuid)?.characteristics?.firstOrNull { it.properties and writable != 0 } ?: continue
            return Link(gatt, target, maxOf(SMALL, mtu - 3)).also { link = it }
        }
        gatt.disconnect()
        throw IllegalStateException("this device has no Bluetooth printing service steel knows")
    }
}
