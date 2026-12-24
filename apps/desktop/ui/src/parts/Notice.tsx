import type { ReactNode } from "react";

/** A page or list with nothing in it, and what to do about that. */
export function Notice({ title, children, action, below = false }: {
  title: string;
  /** The page already has a heading. */
  below?: boolean;
  children?: ReactNode;
  action?: ReactNode;
}) {
  const Heading = below ? "h2" : "h1";
  return (
    <div className="notice">
      <Heading>{title}</Heading>
      {children && <p>{children}</p>}
      {action}
    </div>
  );
}

export function InstallLink() {
  return <a className="button primary" href="#/addons">Install an addon</a>;
}

/** One failure with its own way to try again. */
export function Failure({ message, retry, label = "Try again" }: {
  message: string;
  retry?: () => void;
  label?: string;
}) {
  return (
    <div className="failure">
      <span>{message}</span>
      {retry && <button type="button" onClick={retry}>{label}</button>}
    </div>
  );
}
