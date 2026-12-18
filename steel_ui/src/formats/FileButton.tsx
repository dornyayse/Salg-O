import * as React from "react";

import { Button } from "@/components/ui/button";

/**
 * A file picker that looks like the buttons beside it.
 *
 * The browser's own input is a label, a "Choose File" button and "No file chosen" — three
 * things in a toolbar of single buttons, wrapping onto a line of its own on a phone. This is
 * one button; choosing the same file twice fires twice, which is what somebody who has just
 * fixed the file expects.
 */
export function FileButton({
  accept,
  disabled,
  onFile,
  children,
}: {
  accept: string;
  disabled?: boolean;
  onFile: (file: File) => void;
  children: React.ReactNode;
}) {
  const input = React.useRef<HTMLInputElement>(null);
  return (
    <>
      <input
        ref={input}
        type="file"
        accept={accept}
        className="hidden"
        onChange={(e) => {
          const file = e.currentTarget.files?.[0];
          e.currentTarget.value = "";
          if (file) onFile(file);
        }}
      />
      <Button
        type="button"
        variant="outline"
        size="sm"
        disabled={disabled}
        onClick={() => input.current?.click()}
      >
        {children}
      </Button>
    </>
  );
}
