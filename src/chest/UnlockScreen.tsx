import { AlertTriangle, Info, KeyRound, Lock, LockOpen, Search, ShieldCheck, Timer } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { api, on, pickChest } from "../api";
import { PasswordField } from "../components/PasswordField";
import type { ChestStatus, Progress } from "../types";
import { clsx, errCode, errMessage, formatBytes, tildify } from "../util";

const REASONS: Record<string, string> = {
  timeout: "This chest was locked automatically because its unlock time ran out.",
  sleep: "This chest was locked because your Mac went to sleep.",
  screen_lock: "This chest was locked because your screen was locked.",
  closed: "This chest was locked after its window was closed.",
  quit: "This chest was locked when Chestlock quit.",
};

export function UnlockScreen({
  status, lockReason, onUnlocked,
}: { status: ChestStatus; lockReason: string | null; onUnlocked: (s: ChestStatus) => void }) {
  const [pw, setPw] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [shake, setShake] = useState(false);
  const [showHint, setShowHint] = useState(false);
  const [progress, setProgress] = useState<Progress | null>(null);
  const [attempts, setAttempts] = useState(0);
  const [coolUntil, setCoolUntil] = useState(0);
  const [now, setNow] = useState(Date.now());
  const input = useRef<HTMLInputElement>(null);

  useEffect(() => on<Progress>("chest-progress", (p) => p.id === status.id && p.phase === "decrypting" && setProgress(p)), [status.id]);
  useEffect(() => {
    input.current?.focus();
  }, []);

  const unlocking = busy || status.state === "unlocking";
  const coolLeft = Math.max(0, Math.ceil((coolUntil - now) / 1000));
  const cooling = coolLeft > 0;

  useEffect(() => {
    if (coolUntil <= Date.now()) return;
    const t = setInterval(() => {
      setNow(Date.now());
      if (Date.now() >= coolUntil) {
        clearInterval(t);
        setError(null);
        setTimeout(() => input.current?.focus(), 0);
      }
    }, 200);
    return () => clearInterval(t);
  }, [coolUntil]);

  const submit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!pw || unlocking || cooling) return;
    setBusy(true);
    setError(null);
    setProgress(null);
    try {
      const s = await api.unlock(status.id, pw);
      setPw("");
      onUnlocked(s);
    } catch (err) {
      const code = errCode(err);
      const wrong = code === "wrong_password";
      if (wrong || code === "cooldown") {
        const secs = wrong ? 5 : Number((err as { retry_after?: number }).retry_after ?? 5);
        setCoolUntil(Date.now() + secs * 1000);
        setNow(Date.now());
      }
      setError(wrong ? "Incorrect password." : code === "cooldown" ? "Too many attempts." : errMessage(err));
      if (wrong) {
        setAttempts((a) => a + 1);
        setShake(true);
        setTimeout(() => setShake(false), 450);
      }
      setBusy(false);
      setTimeout(() => {
        input.current?.focus();
        input.current?.select();
      }, 30);
    }
  };

  const locate = async () => {
    const p = await pickChest();
    if (!p) return;
    try {
      onUnlocked(await api.locateChest(status.id, p));
    } catch (e) {
      setError(errMessage(e));
    }
  };

  const pct = progress && progress.total_bytes > 0 ? (progress.done_bytes / progress.total_bytes) * 100 : 0;

  return (
    <div className="unlock">
      <div className="unlock-drag" data-tauri-drag-region />
      <div className={clsx("unlock-card", shake && "shake")}>
        <img className="chest-art" src="/doc-icon.png" alt="" draggable={false} />
        <h1>{status.name}</h1>
        <div className="sub" title={status.path}>{tildify(status.path)}</div>

        {!status.exists ? (
          <>
            <div className="notice">
              <AlertTriangle size={15} />
              <span>Chestlock can't find this chest at its last known location. It may have been moved, renamed or be on a disconnected drive.</span>
            </div>
            <button className="btn primary large block" onClick={locate}>
              <Search size={15} /> Locate Chest…
            </button>
            {error && <div className="error-text" style={{ justifyContent: "center", marginTop: 10 }}>{error}</div>}
          </>
        ) : (
          <>
            {status.needs_recovery && (
              <div className="notice">
                <AlertTriangle size={15} />
                <span>This chest wasn't locked properly last time (Chestlock quit unexpectedly). Unlock it to secure your latest changes.</span>
              </div>
            )}
            {lockReason && REASONS[lockReason] && !status.needs_recovery && (
              <div className="notice blue">
                <Info size={15} />
                <span>{REASONS[lockReason]}</span>
              </div>
            )}
            <form onSubmit={submit}>
              <PasswordField
                ref={input}
                value={pw}
                onChange={(v) => {
                  setPw(v);
                  setError(null);
                }}
                placeholder="Password"
                error={!!error}
                disabled={unlocking}
                leading={<KeyRound size={15} style={{ position: "absolute", left: 13, color: "var(--text-3)", zIndex: 1 }} />}
              />
              {unlocking ? (
                <div className="unlock-progress">
                  <div className={clsx("progress", !progress && "indeterminate")}>
                    <div style={{ width: `${pct}%` }} />
                  </div>
                  <div className="lbl">
                    <span>{progress ? "Decrypting files…" : "Checking password…"}</span>
                    <span>{progress ? `${formatBytes(progress.done_bytes)} / ${formatBytes(progress.total_bytes)}` : ""}</span>
                  </div>
                </div>
              ) : (
                <button className="btn primary large block" type="submit" disabled={!pw || cooling}>
                  {cooling ? <><Timer size={15} /> Try again in {coolLeft}s</> : <><LockOpen size={15} /> Unlock</>}
                </button>
              )}
              {error && <div className="error-text" style={{ justifyContent: "center" }}><AlertTriangle size={13} />{error}</div>}
            </form>
            {status.hint && (attempts > 0 || showHint) ? (
              <div className="hint-box">Hint: {status.hint}</div>
            ) : status.hint ? (
              <div className="links">
                <button className="link" onClick={() => setShowHint(true)}>Show password hint</button>
              </div>
            ) : null}
          </>
        )}
      </div>
      <div className="unlock-foot">
        <ShieldCheck size={13} /> End-to-end encrypted on this Mac · XChaCha20-Poly1305 · Argon2id
        <span style={{ opacity: 0.5 }}>·</span>
        <button className="link" style={{ fontSize: 11.5 }} onClick={() => api.showLibrary()}>
          <Lock size={10} style={{ verticalAlign: -1 }} /> All chests
        </button>
      </div>
    </div>
  );
}
