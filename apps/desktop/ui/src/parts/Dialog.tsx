import { useId, useLayoutEffect, useRef, type ReactNode } from "react";

/** Holds the keyboard until it is closed, and then gives it back. */
export function Dialog({ title, close, children }: {
  title: string;
  /** Also called for the Esc key. */
  close: () => void;
  children: ReactNode;
}) {
  const box = useRef<HTMLDialogElement>(null);
  const heading = useId();
  useLayoutEffect(() => {
    const dialog = box.current;
    dialog?.showModal();
    return () => dialog?.close();
  }, []);
  return (
    <dialog
      ref={box}
      aria-labelledby={heading}
      // Keys belong to the dialog, not to the page behind it.
      onKeyDown={(event) => event.stopPropagation()}
      onCancel={(event) => {
        event.preventDefault();
        close();
      }}
    >
      <h2 id={heading}>{title}</h2>
      {children}
    </dialog>
  );
}
