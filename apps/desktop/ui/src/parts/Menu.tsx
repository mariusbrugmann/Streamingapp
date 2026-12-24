import { useEffect, useRef, useState, type KeyboardEvent } from "react";

export type Item = { key: string; name: string; chosen: boolean; note?: string | null; off?: boolean };

/** A button that shows its current value and opens a list of others. */
export function Menu({ label, value, items, choose, onOpen }: {
  label: string;
  value: string;
  items: Item[];
  choose: (key: string) => void;
  /** The controls stay visible as long as a menu is open. */
  onOpen: (open: boolean) => void;
}) {
  const [open, setOpen] = useState(false);
  const button = useRef<HTMLButtonElement>(null);
  const list = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!open) return;
    onOpen(true);
    const chosen = list.current?.querySelector<HTMLElement>('[aria-checked="true"]');
    (chosen ?? (list.current?.firstElementChild as HTMLElement | null))?.focus();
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
    const all = [...(list.current?.children ?? [])] as HTMLElement[];
    const at = all.indexOf(document.activeElement as HTMLElement);
    const last = all.length - 1;
    const to = { ArrowDown: at === last ? 0 : at + 1, ArrowUp: at <= 0 ? last : at - 1,
      Home: 0, End: last }[event.key];
    if (to !== undefined) all[to]?.focus();
    else if (event.key === "Escape") {
      setOpen(false);
      button.current?.focus();
    } else if (event.key === "Tab") return setOpen(false);
    else return;
    event.preventDefault();
    event.stopPropagation();
  };

  return (
    <div className="menu">
      <button
        ref={button}
        type="button"
        aria-haspopup="menu"
        aria-expanded={open}
        aria-label={`${label} ${value}`}
        onClick={() => setOpen(!open)}
      >
        <span className="dim">{label}</span> <span className="value">{value}</span>
      </button>
      {open && (
        <div role="menu" aria-label={label} ref={list} onKeyDown={move}>
          {items.map((item) => (
            <button
              key={item.key}
              type="button"
              role="menuitemradio"
              aria-checked={item.chosen}
              aria-disabled={item.off}
              tabIndex={-1}
              onClick={(event) => {
                if (item.off) return;
                setOpen(false);
                // After a mouse click, keys should go to the player again.
                if (event.detail === 0) button.current?.focus();
                choose(item.key);
              }}
            >
              {item.name}
              {item.note && <span className="dim">{item.note}</span>}
            </button>
          ))}
        </div>
      )}
    </div>
  );
}
