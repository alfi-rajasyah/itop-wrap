import type { MouseEvent, ReactNode } from "react";

/**
 * A disabled (not busy) button that has a tooltip: rendered aria-disabled and focusable rather
 * than natively disabled, so the tooltip and its description reach keyboard and VoiceOver users.
 */
export function explainedDisabled(disabled: boolean | undefined, busy: boolean | undefined, tooltip: ReactNode): boolean {
  return !!disabled && !busy && tooltip != null && tooltip !== "" && tooltip !== false;
}

/** The click of an aria-disabled button (mouse, Return or Space): nothing happens, no form submits. */
export function blockClick(e: MouseEvent<HTMLButtonElement>) {
  e.preventDefault();
  e.stopPropagation();
}
