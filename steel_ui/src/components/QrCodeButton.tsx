import { useState } from "react";
import { FormattedMessage, useIntl } from "react-intl";
import { QrCodeIcon } from "lucide-react";

import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { download } from "@/formats/table";
import { qrDataUri, qrSvg } from "@/lib/qr";

/** How wide a saved PNG is: enough for a poster, and every module a whole number of pixels. */
const PNG_SIZE = 1200;

/**
 * **A link as a QR code**: a button that shows it large, to be scanned off the screen, and
 * saves it — PNG for a document or a chat, SVG for a printer, which keeps its edges sharp at
 * any size. Drawn by `lib/qr.ts`, the encoder the slips use.
 */
export function QrCodeButton({
  text,
  title,
  fileName = "qr",
  size = "icon",
}: {
  /** What the code holds — usually a link. */
  text: string;
  /** Above the code: what it opens. */
  title: string;
  /** The saved file's name, without its extension. */
  fileName?: string;
  size?: "icon" | "sm";
}) {
  const intl = useIntl();
  const [open, setOpen] = useState(false);
  const label = intl.formatMessage({ defaultMessage: "QR code", description: "Button showing a link as a QR code" });

  const savePng = async () => {
    const image = new Image();
    image.src = qrDataUri(text);
    await image.decode();
    const canvas = document.createElement("canvas");
    canvas.width = PNG_SIZE;
    canvas.height = PNG_SIZE;
    const context = canvas.getContext("2d");
    if (!context) return;
    // Hard edges: a scaled-up code drawn smooth is a code drawn grey.
    context.imageSmoothingEnabled = false;
    context.drawImage(image, 0, 0, PNG_SIZE, PNG_SIZE);
    const blob = await new Promise<Blob | null>((resolve) => canvas.toBlob(resolve, "image/png"));
    if (blob) download(`${fileName}.png`, new Uint8Array(await blob.arrayBuffer()), "image/png");
  };

  return (
    <>
      <Button
        type="button"
        variant="outline"
        size={size}
        onClick={() => setOpen(true)}
        aria-label={label}
        title={label}
      >
        <QrCodeIcon />
        {size === "sm" ? label : null}
      </Button>
      <Dialog open={open} onOpenChange={setOpen}>
        <DialogContent className="sm:max-w-md">
          <DialogHeader>
            <DialogTitle>{title}</DialogTitle>
            <DialogDescription className="break-all">{text}</DialogDescription>
          </DialogHeader>
          <img src={qrDataUri(text)} alt={label} className="mx-auto aspect-square w-full max-w-80 [image-rendering:pixelated]" />
          <DialogFooter className="gap-2 sm:justify-between">
            <div className="flex gap-2">
              <Button type="button" variant="outline" onClick={() => void savePng()}>
                <FormattedMessage defaultMessage="Save as image" description="Saves a QR code as a PNG" />
              </Button>
              <Button type="button" variant="outline" onClick={() => download(`${fileName}.svg`, qrSvg(text), "image/svg+xml")}>
                <FormattedMessage defaultMessage="Save as SVG" description="Saves a QR code as an SVG, for printing" />
              </Button>
            </div>
            <Button type="button" onClick={() => setOpen(false)}>
              <FormattedMessage defaultMessage="Done" description="Closes the QR code dialog" />
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </>
  );
}
