import { useId, type ReactNode } from "react";

type About = { id: string; "aria-invalid": boolean; "aria-describedby": string | undefined };

/** A label, what belongs to it, and what is wrong with it. */
export function Field({ label, unit, problem, children }: {
  label: string;
  unit?: string;
  problem?: string;
  children: (about: About) => ReactNode;
}) {
  const id = useId();
  const describedBy = problem ? `${id}-problem` : undefined;
  return (
    <div className="field">
      <label htmlFor={id}>{label}{unit && <span className="dim"> in {unit}</span>}</label>
      {children({ id, "aria-invalid": !!problem, "aria-describedby": describedBy })}
      {problem && <p id={describedBy} className="bad">{problem}</p>}
    </div>
  );
}
