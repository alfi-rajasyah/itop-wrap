import type { MouseEvent } from "react";

/** On a modal's backdrop and outer wrapper (onMouseDown): a click right on them would move the
 *  focus to <body>, where the modal's Esc, ⌘↩ and Tab trap no longer apply, so it keeps the
 *  focus where it is. Only for the element itself, not what bubbles up from the panel or from a
 *  popover portalled out of it. */
export function keepModalFocus(e: MouseEvent<HTMLElement>) {
  if (e.target === e.currentTarget) e.preventDefault();
}
