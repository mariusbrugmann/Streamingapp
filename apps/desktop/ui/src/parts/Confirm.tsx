import type { ReactNode } from "react";
import { Dialog } from "./Dialog.tsx";

/** Says what is lost before something is deleted. Doing nothing is the first choice. */
export function Confirm({ title, children, action, keep = "Cancel", confirm, close }: {
  title: string;
  children: ReactNode;
  action: string;
  keep?: string;
  confirm: () => void;
  close: () => void;
}) {
  return (
    <Dialog title={title} close={close}>
      {children}
      <div className="actions">
        <button type="button" onClick={close}>{keep}</button>
        <button type="button" className="danger" onClick={confirm}>{action}</button>
      </div>
    </Dialog>
  );
}
