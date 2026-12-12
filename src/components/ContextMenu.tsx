import { Check, ChevronRight } from "lucide-react";
import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { createPortal } from "react-dom";

export type MenuEntry =
  | { sep: true }
  | { label: string; header: true }
  | {
      label: string;
      icon?: ReactNode;
      shortcut?: string;
      danger?: boolean;
      disabled?: boolean;
      checked?: boolean;
      onClick: () => void;
    }
  | {
      label: string;
      icon?: ReactNode;
      /** Loaded when the submenu first opens. */
      submenu: () => Promise<MenuEntry[]>;
    };

export function ContextMenu({ x, y, items, onClose }: { x: number; y: number; items: MenuEntry[]; onClose: () => void }) {
  const ref = useRef<HTMLDivElement>(null);
  const [pos, setPos] = useState({ left: x, top: y });

  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const r = el.getBoundingClientRect();
    setPos({
      left: Math.max(6, Math.min(x, window.innerWidth - r.width - 6)),
      top: Math.max(6, y + r.height > window.innerHeight - 6 ? y - r.height : y),
    });
  }, [x, y]);

  useEffect(() => {
    const close = (e: Event) => {
      // Clicks inside the menu or one of its submenus (rendered in a portal) stay open.
      if (e.target instanceof Element && e.target.closest(".menu")) return;
      onClose();
    };
    const key = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.stopPropagation();
        onClose();
      }
    };
    window.addEventListener("mousedown", close, true);
    window.addEventListener("blur", onClose);
    window.addEventListener("keydown", key, true);
    window.addEventListener("resize", onClose);
    return () => {
      window.removeEventListener("mousedown", close, true);
      window.removeEventListener("blur", onClose);
      window.removeEventListener("keydown", key, true);
      window.removeEventListener("resize", onClose);
    };
  }, [onClose]);

  return (
    <div className="menu" ref={ref} style={pos} onContextMenu={(e) => e.preventDefault()}>
      <MenuList items={items} onClose={onClose} />
    </div>
  );
}

function MenuList({ items, onClose }: { items: MenuEntry[]; onClose: () => void }) {
  const [sub, setSub] = useState<{ index: number; rect: DOMRect } | null>(null);
  const hasChecks = items.some((i) => "checked" in i && i.checked !== undefined);
  const timer = useRef<number>(0);
  useEffect(() => () => clearTimeout(timer.current), []);

  return (
    <>
      {items.map((it, i) => {
        if ("sep" in it) return <div key={i} className="menu-sep" />;
        if ("header" in it) return <div key={i} className="menu-label">{it.label}</div>;
        if ("submenu" in it) {
          const open = (el: HTMLElement) => setSub({ index: i, rect: el.getBoundingClientRect() });
          return (
            <button
              key={i}
              className={`menu-item ${sub?.index === i ? "hover" : ""}`}
              onMouseEnter={(e) => {
                const el = e.currentTarget;
                clearTimeout(timer.current);
                timer.current = window.setTimeout(() => open(el), 90);
              }}
              onClick={(e) => open(e.currentTarget)}
            >
              {hasChecks && <span className="menu-check" />}
              {it.icon}
              <span>{it.label}</span>
              <ChevronRight size={13} className="menu-chevron" />
            </button>
          );
        }
        return (
          <button
            key={i}
            className={`menu-item ${it.danger ? "danger" : ""}`}
            disabled={it.disabled}
            onMouseEnter={() => {
              clearTimeout(timer.current);
              timer.current = window.setTimeout(() => setSub(null), 120);
            }}
            onClick={() => {
              onClose();
              it.onClick();
            }}
          >
            {hasChecks && <span className="menu-check">{it.checked && <Check size={13} />}</span>}
            {it.icon}
            <span>{it.label}</span>
            {it.shortcut && <span className="shortcut">{it.shortcut}</span>}
          </button>
        );
      })}
      {sub && "submenu" in items[sub.index] && (
        <Submenu
          key={sub.index}
          anchor={sub.rect}
          load={(items[sub.index] as { submenu: () => Promise<MenuEntry[]> }).submenu}
          onClose={onClose}
        />
      )}
    </>
  );
}

function Submenu({ anchor, load, onClose }: { anchor: DOMRect; load: () => Promise<MenuEntry[]>; onClose: () => void }) {
  const ref = useRef<HTMLDivElement>(null);
  const [items, setItems] = useState<MenuEntry[] | null>(null);
  const [pos, setPos] = useState({ left: anchor.right + 2, top: anchor.top - 6 });

  useEffect(() => {
    let live = true;
    load()
      .then((r) => live && setItems(r))
      .catch(() => live && setItems([{ label: "Couldn't load applications", header: true }]));
    return () => {
      live = false;
    };
  }, [load]);

  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const r = el.getBoundingClientRect();
    const right = anchor.right + 2;
    const left = right + r.width > window.innerWidth - 6 ? anchor.left - r.width - 2 : right;
    const top = Math.max(6, Math.min(anchor.top - 6, window.innerHeight - r.height - 6));
    setPos({ left: Math.max(6, left), top });
  }, [anchor, items]);

  // Portal: the parent menu's backdrop-filter would otherwise become the
  // containing block of this fixed-position element.
  return createPortal(
    <div className="menu submenu" ref={ref} style={pos} onContextMenu={(e) => e.preventDefault()}>
      {items ? <MenuList items={items} onClose={onClose} /> : <div className="menu-label">Loading…</div>}
    </div>,
    document.body,
  );
}
