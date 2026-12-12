import { AlertTriangle, Clock, DoorClosed, EyeOff, FolderOpen, Info, KeyRound, Moon, MonitorSmartphone, Settings2, ShieldAlert, Timer, Unlock } from "lucide-react";
import { useState } from "react";
import { api } from "../api";
import { Modal } from "../components/Modal";
import { PasswordField, StrengthMeter, Switch } from "../components/PasswordField";
import { useToast } from "../components/Toasts";
import type { ChestSettings, ChestStatus, CloseBehavior } from "../types";
import { clsx, errCode, errMessage, formatBytes, formatDateLong, formatDuration, tildify } from "../util";

const AUTO_LOCK = [0, 300, 900, 1800, 3600, 7200, 14400, 28800];
const GRACE = [60, 300, 900, 1800, 3600, 7200];

type Tab = "lock" | "security" | "info";

export function SettingsDialog({ status, onClose, onRemoved }: { status: ChestStatus; onClose: () => void; onRemoved: () => void }) {
  const [tab, setTab] = useState<Tab>("lock");
  const [s, setS] = useState<ChestSettings>(status.settings!);
  const [saving, setSaving] = useState(false);
  const toast = useToast();

  const save = async (next: ChestSettings) => {
    setS(next);
    setSaving(true);
    try {
      await api.updateSettings(status.id, next);
    } catch (e) {
      toast(errMessage(e), { kind: "error" });
    } finally {
      setSaving(false);
    }
  };

  return (
    <Modal onClose={onClose} wide>
      <div className="modal-head" style={{ paddingBottom: 14 }}>
        <div className="modal-icon"><Settings2 size={20} /></div>
        <div>
          <h2>“{status.name}” settings</h2>
          <p>Settings are stored encrypted inside the chest.</p>
        </div>
      </div>
      <div className="settings-tabs">
        <button className={clsx(tab === "lock" && "on")} onClick={() => setTab("lock")}><Timer size={14} /> Auto-lock</button>
        <button className={clsx(tab === "security" && "on")} onClick={() => setTab("security")}><KeyRound size={14} /> Password & Security</button>
        <button className={clsx(tab === "info" && "on")} onClick={() => setTab("info")}><Info size={14} /> About</button>
      </div>
      <div className="modal-body" style={{ minHeight: 330 }}>
        {tab === "lock" && <LockTab s={s} save={save} />}
        {tab === "security" && <SecurityTab status={status} s={s} save={save} onRemoved={onRemoved} />}
        {tab === "info" && <InfoTab status={status} />}
      </div>
      <div className="modal-foot">
        {saving && <span className="muted" style={{ display: "flex", alignItems: "center", gap: 6 }}><span className="spinner" style={{ width: 12, height: 12 }} /> Saving…</span>}
        <span className="spacer" />
        <button className="btn primary" onClick={onClose}>Done</button>
      </div>
    </Modal>
  );
}

function DurationSelect({
  value, options, zeroLabel, onChange,
}: { value: number; options: number[]; zeroLabel?: string; onChange: (v: number) => void }) {
  const custom = !options.includes(value);
  const [customMode, setCustomMode] = useState(custom);
  const [mins, setMins] = useState(String(Math.max(1, Math.round(value / 60))));
  return (
    <>
      <select
        className="input"
        value={customMode ? "custom" : String(value)}
        onChange={(e) => {
          if (e.target.value === "custom") {
            setCustomMode(true);
            return;
          }
          setCustomMode(false);
          onChange(Number(e.target.value));
        }}
      >
        {options.map((o) => (
          <option key={o} value={o}>{o === 0 ? zeroLabel : formatDuration(o)}</option>
        ))}
        <option value="custom">Custom…</option>
      </select>
      {customMode && (
        <div className="row" style={{ gap: 6 }}>
          <input
            className="input"
            style={{ width: 70 }}
            type="number"
            min={1}
            max={10080}
            value={mins}
            onChange={(e) => setMins(e.target.value)}
            onBlur={() => {
              const m = Math.max(1, Math.min(10080, Math.round(Number(mins) || 1)));
              setMins(String(m));
              onChange(m * 60);
            }}
            onKeyDown={(e) => e.key === "Enter" && (e.target as HTMLInputElement).blur()}
          />
          <span className="muted">min</span>
        </div>
      )}
    </>
  );
}

function LockTab({ s, save }: { s: ChestSettings; save: (s: ChestSettings) => void }) {
  const closeMode = s.close_behavior.mode;
  const closeSecs = s.close_behavior.mode === "delay" ? s.close_behavior.secs : 300;
  const setClose = (c: CloseBehavior) => save({ ...s, close_behavior: c });
  return (
    <div>
      <div className="set-row">
        <div className="set-icon"><Clock size={16} /></div>
        <div className="txt">
          <b>Maximum unlocked time</b>
          <small>{s.auto_lock_secs ? `Locks ${formatDuration(s.auto_lock_secs)} after unlocking, even if you're using it.` : "Stays unlocked as long as Chestlock is running (default)."}</small>
        </div>
        <div className="ctl">
          <DurationSelect
            value={s.auto_lock_secs ?? 0}
            options={AUTO_LOCK}
            zeroLabel="Until Chestlock quits"
            onChange={(v) => save({ ...s, auto_lock_secs: v === 0 ? null : v })}
          />
        </div>
      </div>
      <div className="set-row" style={{ alignItems: "flex-start" }}>
        <div className="set-icon"><DoorClosed size={16} /></div>
        <div className="txt">
          <b>When the chest window is closed</b>
          <small>Keep the chest open for a little while after closing its window, so you can come back without typing your password again.</small>
          <div className="radio-group" style={{ marginTop: 10 }}>
            <div className={clsx("radio", closeMode === "immediate" && "on")} onClick={() => setClose({ mode: "immediate" })}>
              <div className="dot" /><div><b>Lock immediately</b><small>Default. Most secure.</small></div>
            </div>
            <div className={clsx("radio", closeMode === "delay" && "on")} onClick={() => closeMode !== "delay" && setClose({ mode: "delay", secs: closeSecs })}>
              <div className="dot" />
              <div style={{ flex: 1 }}>
                <b>Keep unlocked for a while</b>
                <small>Locks after the chosen delay once the window is closed.</small>
              </div>
              {closeMode === "delay" && (
                <div className="row" style={{ gap: 6 }} onClick={(e) => e.stopPropagation()}>
                  <DurationSelect value={closeSecs} options={GRACE} onChange={(v) => setClose({ mode: "delay", secs: v })} />
                </div>
              )}
            </div>
            <div className={clsx("radio", closeMode === "app_quit" && "on")} onClick={() => setClose({ mode: "app_quit" })}>
              <div className="dot" /><div><b>Keep unlocked until Chestlock quits</b><small>Chestlock keeps running in the menu bar.</small></div>
            </div>
          </div>
        </div>
      </div>
      <div className="set-row">
        <div className="set-icon"><Moon size={16} /></div>
        <div className="txt"><b>Lock when the Mac goes to sleep</b><small>Recommended for laptops.</small></div>
        <div className="ctl"><Switch on={s.lock_on_sleep} onChange={(v) => save({ ...s, lock_on_sleep: v })} /></div>
      </div>
      <div className="set-row">
        <div className="set-icon"><MonitorSmartphone size={16} /></div>
        <div className="txt"><b>Lock when the screen is locked</b><small>Also triggers with the screen saver password or ⌃⌘Q.</small></div>
        <div className="ctl"><Switch on={s.lock_on_screen_lock} onChange={(v) => save({ ...s, lock_on_screen_lock: v })} /></div>
      </div>
      <div className="set-row">
        <div className="set-icon"><EyeOff size={16} /></div>
        <div className="txt"><b>Show hidden files</b><small>Files whose names begin with a dot.</small></div>
        <div className="ctl"><Switch on={s.show_hidden} onChange={(v) => save({ ...s, show_hidden: v })} /></div>
      </div>
    </div>
  );
}

function SecurityTab({ status, onRemoved }: { status: ChestStatus; s: ChestSettings; save: (s: ChestSettings) => void; onRemoved: () => void }) {
  const [old, setOld] = useState("");
  const [pw, setPw] = useState("");
  const [pw2, setPw2] = useState("");
  const [hint, setHint] = useState(status.hint ?? "");
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const [confirmRemove, setConfirmRemove] = useState(false);
  const [removeText, setRemoveText] = useState("");
  const toast = useToast();

  const change = async () => {
    setBusy(true);
    setErr(null);
    try {
      await api.changePassword(status.id, old, pw, hint.trim() || null);
      toast("Password changed");
      setOld(""); setPw(""); setPw2("");
    } catch (e) {
      setErr(errCode(e) === "wrong_password" ? "The current password is incorrect." : errMessage(e));
    } finally {
      setBusy(false);
    }
  };

  const remove = async () => {
    setBusy(true);
    try {
      const p = await api.removeProtection(status.id);
      toast(`Decrypted to ${tildify(p)}`);
      onRemoved();
    } catch (e) {
      toast(errMessage(e), { kind: "error" });
      setBusy(false);
    }
  };

  const can = old && pw.length >= 4 && pw === pw2 && !busy;
  return (
    <div style={{ display: "flex", flexDirection: "column", gap: 16 }}>
      <div style={{ display: "flex", flexDirection: "column", gap: 10 }}>
        <div className="label">Change password</div>
        <div className="hint" style={{ marginTop: -4 }}>Your files don't need to be re-encrypted — only the key that protects them.</div>
        <PasswordField value={old} onChange={setOld} placeholder="Current password" />
        <div className="two-col">
          <div className="field">
            <PasswordField value={pw} onChange={setPw} placeholder="New password" />
            <StrengthMeter password={pw} />
          </div>
          <PasswordField value={pw2} onChange={setPw2} placeholder="Confirm new password" error={!!pw2 && pw !== pw2} />
        </div>
        <input className="input" value={hint} onChange={(e) => setHint(e.target.value)} placeholder="Password hint (optional)" />
        {err && <div className="error-text"><AlertTriangle size={13} /> {err}</div>}
        <div><button className="btn primary" disabled={!can} onClick={change}><KeyRound size={14} /> Change Password</button></div>
      </div>

      <div className="danger-zone">
        <div className="set-row">
          <div className="set-icon" style={{ background: "var(--danger-soft)", color: "var(--danger)" }}><ShieldAlert size={16} /></div>
          <div className="txt">
            <b>Remove protection</b>
            <small>Decrypts everything back into a regular folder named “{status.name}” next to the chest, and deletes the chest.</small>
          </div>
          <div className="ctl">
            {!confirmRemove && <button className="btn danger-ghost" onClick={() => setConfirmRemove(true)}><Unlock size={14} /> Remove…</button>}
          </div>
        </div>
        {confirmRemove && (
          <div style={{ display: "flex", flexDirection: "column", gap: 8, paddingBottom: 12 }}>
            <div className="hint">Type <b>{status.name}</b> to confirm. Your files will no longer be encrypted.</div>
            <div className="row">
              <input className="input grow" value={removeText} autoFocus onChange={(e) => setRemoveText(e.target.value)} />
              <button className="btn" onClick={() => setConfirmRemove(false)}>Cancel</button>
              <button className="btn danger" disabled={removeText !== status.name || busy} onClick={remove}>Decrypt Permanently</button>
            </div>
          </div>
        )}
      </div>
    </div>
  );
}

function InfoTab({ status }: { status: ChestStatus }) {
  return (
    <div style={{ display: "flex", flexDirection: "column", gap: 16 }}>
      <dl className="info-grid">
        <dt>Location</dt>
        <dd>
          {tildify(status.path)}{" "}
          <button className="link" onClick={() => api.revealChest(status.id)}><FolderOpen size={11} style={{ verticalAlign: -1 }} /> Show</button>
        </dd>
        <dt>Contents</dt><dd>{status.file_count ?? 0} files · {formatBytes(status.total_size)}</dd>
        <dt>Unlocked</dt><dd>{status.unlocked_at ? formatDateLong(status.unlocked_at) : "—"}</dd>
        <dt>Last saved</dt><dd>{status.last_sync ? formatDateLong(status.last_sync) : "—"}</dd>
        <dt>Chest ID</dt><dd className="mono">{status.id}</dd>
        <dt>Working copy</dt><dd className="mono" style={{ fontSize: 11 }}>{status.workspace}</dd>
      </dl>
      <div className="notice blue" style={{ marginBottom: 0 }}>
        <Info size={15} />
        <span>
          While unlocked, files live in a private working folder on this Mac (excluded from Spotlight and Time Machine).
          Changes are encrypted back into the chest every couple of minutes and when it locks; the working folder is then deleted.
        </span>
      </div>
      <div className="notice blue" style={{ marginBottom: 0 }}>
        <KeyRound size={15} />
        <span>Encryption: XChaCha20-Poly1305 (256-bit) per file in 1 MB authenticated chunks. Key derived with Argon2id (64 MB, 3 passes). File and folder names are encrypted.</span>
      </div>
    </div>
  );
}
