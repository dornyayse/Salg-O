/**
 * A SPORTident station over **WebUSB**, shaped like a Web Serial port — for Chrome on Android.
 *
 * Chrome on Android has Web Serial for Bluetooth only, so a station on a USB-OTG cable never
 * appears in its picker. It does have WebUSB, and the station's USB side is a Silicon Labs
 * CP210x bridge, which takes four vendor requests to set up and then is two bulk endpoints.
 * That is what this does — the same four requests as the APK's driver
 * (`steel_si/src/transport/cp210x.rs`) — and hands back a port with `readable` and `writable`
 * streams, so `api/browserStation.ts` reads it exactly as it reads a serial port.
 *
 * **Android only.** Everywhere else Web Serial reaches the station through the system's
 * driver and works; this is offered where that cannot (`overWebUsb`).
 */

/** SPORTident's pair: the vendor id alone matches every CP210x cable in the world. */
const VENDOR_ID = 0x10c4;
const PRODUCT_ID = 0x800a;

const INTERFACE = 0;
const PACKET = 64;

const IFC_ENABLE = 0x00;
const SET_LINE_CTL = 0x03;
const SET_MHS = 0x07;
const SET_BAUDRATE = 0x1e;
const UART_ENABLE = 0x0001;
const EIGHT_NONE_ONE = 0x0800;
const DTR_AND_RTS = 0x0303;

/** The few WebUSB types used here; the DOM library has none. */
interface UsbEndpoint {
  endpointNumber: number;
  direction: "in" | "out";
  type: string;
}
interface UsbDeviceLike {
  vendorId: number;
  productId: number;
  opened: boolean;
  configuration: {
    interfaces: { interfaceNumber: number; alternate: { endpoints: UsbEndpoint[] } }[];
  } | null;
  open(): Promise<void>;
  close(): Promise<void>;
  selectConfiguration(value: number): Promise<void>;
  claimInterface(n: number): Promise<void>;
  releaseInterface(n: number): Promise<void>;
  controlTransferOut(
    setup: { requestType: "vendor"; recipient: "interface"; request: number; value: number; index: number },
    data?: BufferSource,
  ): Promise<{ status: string }>;
  transferIn(endpoint: number, length: number): Promise<{ status: string; data?: DataView }>;
  transferOut(endpoint: number, data: BufferSource): Promise<{ status: string }>;
  clearHalt(direction: "in" | "out", endpoint: number): Promise<void>;
}
interface UsbLike {
  requestDevice(options: { filters: { vendorId: number; productId: number }[] }): Promise<UsbDeviceLike>;
  getDevices(): Promise<UsbDeviceLike[]>;
}

/** Whether to reach the station over WebUSB: Chrome on Android, where Web Serial cannot. */
export function overWebUsb(): boolean {
  return (
    typeof navigator !== "undefined" &&
    "usb" in navigator &&
    /Android/i.test(navigator.userAgent)
  );
}

const isAStation = (d: UsbDeviceLike) => d.vendorId === VENDOR_ID && d.productId === PRODUCT_ID;

/** One station on the cable, as a serial port. */
class Cp210xPort {
  readable: ReadableStream<Uint8Array> | null = null;
  writable: WritableStream<Uint8Array> | null = null;
  private closing = false;

  constructor(private readonly device: UsbDeviceLike) {}

  async open({ baudRate }: { baudRate: number }): Promise<void> {
    const device = this.device;
    if (!device.opened) await device.open();
    if (device.configuration === null) await device.selectConfiguration(1);
    await device.claimInterface(INTERFACE);

    const control = async (request: number, value: number, data?: BufferSource) => {
      const result = await device.controlTransferOut(
        { requestType: "vendor", recipient: "interface", request, value, index: INTERFACE },
        data,
      );
      if (result.status !== "ok") throw new Error(`the station's USB bridge refused request ${request}`);
    };
    const baud = new Uint8Array(4);
    new DataView(baud.buffer).setUint32(0, baudRate, true);
    await control(IFC_ENABLE, UART_ENABLE);
    await control(SET_BAUDRATE, 0, baud);
    await control(SET_LINE_CTL, EIGHT_NONE_ONE);
    await control(SET_MHS, DTR_AND_RTS);

    const endpoints =
      device.configuration?.interfaces.find((i) => i.interfaceNumber === INTERFACE)?.alternate.endpoints ?? [];
    const bulkIn = endpoints.find((e) => e.direction === "in" && e.type === "bulk")?.endpointNumber ?? 1;
    const bulkOut = endpoints.find((e) => e.direction === "out" && e.type === "bulk")?.endpointNumber ?? 1;

    this.closing = false;
    this.readable = new ReadableStream<Uint8Array>({
      pull: async (controller) => {
        // Waits until the station says something; a station between cards says nothing.
        for (;;) {
          try {
            const result = await device.transferIn(bulkIn, PACKET);
            if (result.status === "stall") {
              await device.clearHalt("in", bulkIn);
              continue;
            }
            const data = result.data;
            if (data && data.byteLength > 0) {
              controller.enqueue(new Uint8Array(data.buffer.slice(data.byteOffset, data.byteOffset + data.byteLength)));
              return;
            }
          } catch (err) {
            if (this.closing) {
              controller.close();
              return;
            }
            throw err;
          }
        }
      },
      cancel: () => {
        this.closing = true;
      },
    });
    this.writable = new WritableStream<Uint8Array>({
      write: async (chunk) => {
        const result = await device.transferOut(bulkOut, chunk as BufferSource);
        if (result.status !== "ok") throw new Error("the station did not take what was sent");
      },
    });
  }

  async close(): Promise<void> {
    this.closing = true;
    try {
      await this.device.releaseInterface(INTERFACE);
    } catch {
      // Already gone: the cable was pulled.
    }
    try {
      await this.device.close();
    } catch {
      // As above.
    }
    this.readable = null;
    this.writable = null;
  }
}

/** `navigator.serial`'s two calls, over WebUSB: the picker, and the stations granted before. */
export const webUsbSerial = {
  async requestPort(): Promise<Cp210xPort> {
    const usb = (navigator as unknown as { usb: UsbLike }).usb;
    return new Cp210xPort(await usb.requestDevice({ filters: [{ vendorId: VENDOR_ID, productId: PRODUCT_ID }] }));
  },
  async getPorts(): Promise<Cp210xPort[]> {
    const usb = (navigator as unknown as { usb: UsbLike }).usb;
    return (await usb.getDevices()).filter(isAStation).map((d) => new Cp210xPort(d));
  },
};
