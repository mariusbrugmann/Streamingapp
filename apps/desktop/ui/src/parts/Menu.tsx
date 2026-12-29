import { useEffect, useRef, useState, type KeyboardEvent } from "react";
import { Icon } from "./icons.tsx";

export type Item = {
  key: string;
  name: string;
  /** Missing for things to do rather than to choose. */
  chosen?: boolean;
  note?: string | null;
  off?: boolean;
  /** The menu stays open afterwards. */
  stays?: boolean;
};

export type Group = {
  items: Item[];
  /** For a screen reader, when there is no heading that says enough. */
  name?: string;
  heading?: string;
};

/** A button that shows its current value and opens a list of others. */
export function Menu({ label, value, groups, foot = [], choose, onOpen }: {
  label: string;
  /** Missing for a menu of things to do, which then shows only a sign. */
  value?: string;
  groups: Group[];
  /** Below the list, and always in sight. */
  foot?: Group[];
  choose: (key: string) => void;
  /** The controls stay visible as long as a menu is open. */
  onOpen: (open: boolean) => void;
}) {
  const [open, setOpen] = useState(false);
  const button = useRef<HTMLButtonElement>(null);
  const list = useRef<HTMLDivElement>(null);
  const items = () => [...(list.current?.querySelectorAll<HTMLElement>("button") ?? [])];

  useEffect(() => {
    if (!open) return;
    onOpen(true);
    (items().find((item) => item.ariaChecked === "true") ?? items()[0])?.focus();
    list.current?.scrollIntoView({ block: "nearest" });
    const outside = (event: PointerEvent) => {
      const at = event.target as Node;
      if (!list.current?.contains(at) && !button.current?.contains(at)) setOpen(false);
    };
    addEventListener("pointerdown", outside);
    return () => {
      removeEventListener("pointerdown", outside);
      onOpen(false);
    };
  }, [open, onOpen]);

  const move = (event: KeyboardEvent) => {
    const all = items();
    const at = all.indexOf(document.activeElement as HTMLElement);
    const last = all.length - 1;
    const to = { ArrowDown: at === last ? 0 : at + 1, ArrowUp: at <= 0 ? last : at - 1,
      Home: 0, End: last }[event.key];
    const plain = !event.ctrlKey && !event.altKey && !event.metaKey;
    if (to !== undefined) all[to]?.focus();
    else if (event.key === "Escape") {
      setOpen(false);
      button.current?.focus();
    } else if (event.key === "Tab") return setOpen(false);
    else if (event.key.length === 1 && event.key !== " " && plain) jump(event.key);
    else return;
    event.preventDefault();
    event.stopPropagation();
  };

  /** To the next group whose heading starts with this letter. */
  const jump = (letter: string) => {
    const all = [...(list.current?.querySelectorAll<HTMLElement>("[data-heading]") ?? [])];
    const at = all.indexOf(document.activeElement?.closest<HTMLElement>("[data-heading]")!);
    const next = [...all.slice(at + 1), ...all.slice(0, at + 1)].find((group) =>
      group.dataset["heading"]!.toLowerCase().startsWith(letter.toLowerCase()));
    next?.querySelector("button")?.focus();
  };

  const show = (group: Group, index: number, jumps: boolean) => (
    <div
      key={index}
      role="group"
      aria-label={group.name ?? group.heading ?? label}
      data-heading={jumps ? group.heading : undefined}
    >
      {group.heading && <p className="heading" aria-hidden="true">{group.heading}</p>}
      {group.items.map((item) => (
        <button
          key={item.key}
          type="button"
          role={item.chosen === undefined ? "menuitem" : "menuitemradio"}
          aria-checked={item.chosen}
          aria-disabled={item.off}
          tabIndex={-1}
          data-item={item.key}
          onClick={(event) => {
            if (item.off) return;
            if (!item.stays) {
              setOpen(false);
              // After a mouse click, keys should go to the player again.
              if (event.detail === 0) button.current?.focus();
            }
            choose(item.key);
          }}
        >
          {item.name}
          {item.note && <span className="dim"> {item.note}</span>}
        </button>
      ))}
    </div>
  );

  return (
    <div className="menu">
      <button
        ref={button}
        type="button"
        aria-haspopup="menu"
        aria-expanded={open}
        className={value === undefined ? "icon quiet" : "quiet"}
        aria-label={value === undefined ? label : `${label} ${value}`}
        title={value === undefined ? label : undefined}
        onClick={() => setOpen(!open)}
      >
        {value === undefined ? <Icon name="more" /> : (
          <><span className="dim">{label}</span> <span className="value">{value}</span></>
        )}
      </button>
      {open && (
        <div role="menu" aria-label={label} ref={list} onKeyDown={move}>
          <div className="items">{groups.map((group, index) => show(group, index, true))}</div>
          {foot.length > 0 && (
            <div className="foot">{foot.map((group, index) => show(group, index, false))}</div>
          )}
        </div>
      )}
    </div>
  );
}
