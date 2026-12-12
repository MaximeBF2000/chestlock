import { useEffect } from "react";
import { windowLabel } from "./api";
import { ChestWindow } from "./chest/ChestWindow";
import { ToastProvider } from "./components/Toasts";
import { Library } from "./library/Library";

export function App() {
  const label = windowLabel();
  useEffect(() => {
    // Disable the default WebView context menu everywhere except text fields.
    const h = (e: MouseEvent) => {
      const t = e.target as HTMLElement;
      if (!t.closest("input, textarea")) e.preventDefault();
    };
    window.addEventListener("contextmenu", h);
    return () => window.removeEventListener("contextmenu", h);
  }, []);
  return (
    <ToastProvider>
      {label.startsWith("chest-") ? <ChestWindow id={label.slice("chest-".length)} /> : <Library />}
    </ToastProvider>
  );
}
