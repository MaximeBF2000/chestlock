import { useEffect, type ReactNode } from "react";

export function Modal({
  children, onClose, wide, className,
}: { children: ReactNode; onClose?: () => void; wide?: boolean; className?: string }) {
  useEffect(() => {
    const h = (e: KeyboardEvent) => {
      if (e.key === "Escape" && onClose) {
        e.stopPropagation();
        onClose();
      }
    };
    window.addEventListener("keydown", h, true);
    return () => window.removeEventListener("keydown", h, true);
  }, [onClose]);
  return (
    <div className="modal-backdrop" onMouseDown={(e) => e.target === e.currentTarget && onClose?.()}>
      <div className={`modal ${wide ? "wide" : ""} ${className ?? ""}`} role="dialog" onMouseDown={(e) => e.stopPropagation()}>
        {children}
      </div>
    </div>
  );
}

export function ModalHead({ icon, title, sub, danger }: { icon?: ReactNode; title: ReactNode; sub?: ReactNode; danger?: boolean }) {
  return (
    <div className="modal-head">
      {icon && <div className={`modal-icon ${danger ? "danger" : ""}`}>{icon}</div>}
      <div>
        <h2>{title}</h2>
        {sub && <p>{sub}</p>}
      </div>
    </div>
  );
}

export interface ConfirmOptions {
  title: string;
  message?: ReactNode;
  confirm?: string;
  danger?: boolean;
  icon?: ReactNode;
}

export function ConfirmDialog({ opts, onDone }: { opts: ConfirmOptions; onDone: (ok: boolean) => void }) {
  return (
    <Modal onClose={() => onDone(false)}>
      <ModalHead icon={opts.icon} title={opts.title} sub={opts.message} danger={opts.danger} />
      <div className="modal-foot">
        <button className="btn" onClick={() => onDone(false)}>Cancel</button>
        <button className={`btn ${opts.danger ? "danger" : "primary"}`} autoFocus onClick={() => onDone(true)}>
          {opts.confirm ?? "OK"}
        </button>
      </div>
    </Modal>
  );
}
