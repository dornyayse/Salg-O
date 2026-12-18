import { clsx, type ClassValue } from "clsx";
import { twMerge } from "tailwind-merge";

/** Merge class names, letting later Tailwind utilities win over conflicting earlier
 *  ones. Every shadcn/ui component uses this to make `className` overridable. */
export function cn(...inputs: ClassValue[]) {
  return twMerge(clsx(inputs));
}
