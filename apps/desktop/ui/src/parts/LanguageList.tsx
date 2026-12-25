import { useEffect, useRef, useState } from "react";
import { LANGUAGE_CODES, languageName } from "../format.ts";
import { Choice } from "./Choice.tsx";

const MOST = 10;

type Goal = { code: string; button: "up" | "down" | "remove" } | "add";

/** Languages in the order they are wanted. */
export function LanguageList({ label, add, none, value, onChange }: {
  label: string;
  /** Names the box that adds one. */
  add: string;
  /** What happens while the list is empty. */
  none: string;
  value: string[];
  onChange: (value: string[]) => void;
}) {
  const box = useRef<HTMLDivElement>(null);
  const [said, setSaid] = useState("");
  /** The keyboard would be lost with a button that moves or goes away. */
  const [goal, setGoal] = useState<Goal | null>(null);
  useEffect(() => {
    if (!goal) return;
    const find = (what: string) =>
      box.current?.querySelector<HTMLButtonElement | HTMLSelectElement>(what);
    const of = (code: string, button: string) =>
      find(`[data-language="${CSS.escape(code)}"] [data-do="${button}"]`);
    if (goal === "add") {
      (find("select") ?? of(value.at(-1) ?? "", "remove"))?.focus();
    } else {
      const button = of(goal.code, goal.button);
      (button?.disabled ? of(goal.code, goal.button === "up" ? "down" : "up") : button)?.focus();
    }
    setGoal(null);
  }, [goal, value]);

  const move = (code: string, by: -1 | 1) => {
    const next = value.filter((other) => other !== code);
    const place = value.indexOf(code) + by;
    next.splice(place, 0, code);
    onChange(next);
    setSaid(`${languageName(code)} is now ${place + 1} of ${next.length}`);
    setGoal({ code, button: by === -1 ? "up" : "down" });
  };
  const remove = (code: string) => {
    const next = value.filter((other) => other !== code);
    onChange(next);
    setSaid(`${languageName(code)} is removed`);
    const near = next[Math.min(value.indexOf(code), next.length - 1)];
    setGoal(near ? { code: near, button: "remove" } : "add");
  };
  const others = LANGUAGE_CODES.filter((code) => !value.includes(code))
    .map((code) => ({ value: code, name: languageName(code) }))
    .sort((a, b) => a.name.localeCompare(b.name));
  return (
    <div className="languages" ref={box}>
      <h3>{label}</h3>
      {value.length ? (
        <ol aria-label={label}>
          {value.map((code, at) => {
            const name = languageName(code);
            return (
              <li key={code} data-language={code}>
                <span>{name}</span>
                <button type="button" data-do="up" aria-label={`Move ${name} up`}
                  disabled={at === 0} onClick={() => move(code, -1)}>↑</button>
                <button type="button" data-do="down" aria-label={`Move ${name} down`}
                  disabled={at === value.length - 1} onClick={() => move(code, 1)}>↓</button>
                <button type="button" data-do="remove" aria-label={`Remove ${name}`}
                  onClick={() => remove(code)}>Remove</button>
              </li>
            );
          })}
        </ol>
      ) : <p className="dim">{none}</p>}
      {value.length < MOST && (
        <Choice
          label={add}
          value=""
          options={[{ value: "", name: "Choose one" }, ...others]}
          onChange={(code) => {
            if (!code) return;
            onChange([...value, code]);
            setSaid(`${languageName(code)} is added`);
            setGoal("add");
          }}
        />
      )}
      <p role="status" className="hidden">{said}</p>
    </div>
  );
}
