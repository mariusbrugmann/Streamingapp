import { useId, type ReactNode } from "react";

export function Switch({ label, on, change, children }: {
  label: string;
  on: boolean;
  change: (on: boolean) => void;
  /** What it means. */
  children?: ReactNode;
}) {
  const about = useId();
  return (
    <div className="setting">
      <label className="toggle">
        <input
          type="checkbox"
          className="switch"
          checked={on}
          aria-describedby={children ? about : undefined}
          onChange={(event) => change(event.target.checked)}
        />
        {label}
      </label>
      {children && <p id={about} className="dim">{children}</p>}
    </div>
  );
}
