import { useLayoutEffect, useRef, type ReactNode } from "react";

import {
  ComCardPro,
  ComCardUp,
  PCard,
  SiCard10,
  SiCard11,
  SiCard5,
  SiCard5Alt,
  SiCard6,
  SiCard6Short,
  SiCard8,
  SiCard9,
  Siac,
} from "@/components/SiDevices";

/**
 * One SI card family as its drawing, with a made-up number on it: the picture in the front
 * page's card tooltips. Its own module so the drawings load only when a tooltip first opens.
 * The finger sticks lie on their side, tip to the left, so the number reads across. SI-Card 5 and
 * 6 were made in two shapes each, shown one above the other.
 */
export default function CardPicture({ card }: { card: string }) {
  const drawing = DRAWINGS[card];
  if (!drawing) return null;
  const pictures = Array.isArray(drawing.picture) ? drawing.picture : [drawing.picture];
  return drawing.lying ? (
    <div className="grid justify-items-center gap-1">
      {pictures.map((picture, i) => (
        <div key={i} className="flex h-14 w-36 items-center justify-center">
          <Trimmed className="-rotate-90" scale={1.4}>
            {picture}
          </Trimmed>
        </div>
      ))}
    </div>
  ) : (
    <Trimmed className="flex justify-center [&_svg]:h-20">{pictures}</Trimmed>
  );
}

/**
 * A drawing's frame cut down to what is drawn in it. The drawings share one frame per kind, so
 * a shorter card leaves empty room above its tip, and a picture would sit off-centre by that.
 * With `scale` (pixels per unit of the drawing) every picture keeps the same scale, so two
 * shapes of one family show their real difference in length.
 */
function Trimmed({ className, scale, children }: { className?: string; scale?: number; children: ReactNode }) {
  const ref = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    for (const svg of ref.current?.querySelectorAll("svg") ?? []) {
      const box = svg.getBBox();
      if (!box.width || !box.height) continue;
      svg.setAttribute("viewBox", `${box.x - 0.5} ${box.y - 0.5} ${box.width + 1} ${box.height + 1}`);
      if (scale) svg.style.height = `${(box.height + 1) * scale}px`;
    }
  }, [scale]);
  return (
    <div ref={ref} className={className}>
      {children}
    </div>
  );
}

const DRAWINGS: Record<string, { picture: ReactNode | ReactNode[]; lying?: boolean }> = {
  "SI-Card 5": { picture: [<SiCard5 key="a" number="41234" />, <SiCard5Alt key="b" number="123456" />], lying: true },
  "SI-Card 6": { picture: [<SiCard6 key="a" number="612345" />, <SiCard6Short key="b" number="734567" />], lying: true },
  "SI-Card 8": { picture: <SiCard8 number="2123456" />, lying: true },
  "SI-Card 9": { picture: <SiCard9 number="1234567" />, lying: true },
  "SI-Card 10": { picture: <SiCard10 number="7234567" />, lying: true },
  "SI-Card 11": { picture: <SiCard11 number="9234567" />, lying: true },
  SIAC: { picture: <Siac number="8123456" />, lying: true },
  pCard: { picture: <PCard number="4123456" /> },
  "ComCard Up": { picture: <ComCardUp number="2876543" /> },
  "ComCard Pro": { picture: <ComCardPro number="2865432" /> },
};
