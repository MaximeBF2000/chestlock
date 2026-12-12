import { AlertTriangle, Check, FolderLock, FolderOpen, FolderPlus, ShieldCheck } from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import { api, on, pickFolder } from "../api";
import { FolderIcon } from "../components/FileIcon";
import { Modal, ModalHead } from "../components/Modal";
import { PasswordField, StrengthMeter } from "../components/PasswordField";
import type { FolderInfo, Progress } from "../types";
import { clsx, errMessage, formatBytes, passwordScore, tildify } from "../util";

type Mode = "new" | "protect";
type Original = "trash" | "delete" | "keep";

export function NewChestDialog({ mode, initialFolder, onClose }: { mode: Mode; initialFolder?: string; onClose: () => void }) {
  const [folder, setFolder] = useState<FolderInfo | null>(null);
  const [folderErr, setFolderErr] = useState<string | null>(null);
  const [name, setName] = useState("Private");
  const [location, setLocation] = useState<string>("");
  const [pw, setPw] = useState("");
  const [pw2, setPw2] = useState("");
  const [hint, setHint] = useState("");
  const [original, setOriginal] = useState<Original>("trash");
  const [ack, setAck] = useState(false);
  const [busy, setBusy] = useState(false);
  const [progress, setProgress] = useState<Progress | null>(null);
  const [error, setError] = useState<string | null>(null);
  const job = useRef(`job-${Math.random().toString(36).slice(2)}`);

  useEffect(() => on<Progress>("chest-progress", (p) => p.id === job.current && setProgress(p)), []);

  const loadFolder = async (path: string) => {
    setFolderErr(null);
    try {
      const info = await api.inspectFolder(path);
      setFolder(info);
      if (!info.allowed) setFolderErr(info.reason);
      else if (info.dest_exists) setFolderErr(`“${info.name}.chest” already exists in that location.`);
    } catch (e) {
      setFolderErr(errMessage(e));
    }
  };

  useEffect(() => {
    if (mode === "protect" && initialFolder) loadFolder(initialFolder);
    if (mode === "new") {
      // Default location: Documents.
      setLocation("~/Documents");
    }
  }, [mode, initialFolder]);

  const choose = async () => {
    const p = await pickFolder(mode === "protect" ? "Choose a folder to protect" : "Choose where to save the chest");
    if (!p) return;
    if (mode === "protect") loadFolder(p);
    else setLocation(p);
  };

  const score = passwordScore(pw).score;
  const mismatch = pw2.length > 0 && pw !== pw2;
  const valid =
    pw.length >= 4 && pw === pw2 && ack &&
    (mode === "protect" ? !!folder && folder.allowed && !folder.dest_exists : name.trim().length > 0 && !/[/:]/.test(name));

  const submit = async () => {
    if (!valid || busy) return;
    setBusy(true);
    setError(null);
    try {
      let parent: string;
      let chestName: string;
      if (mode === "protect") {
        parent = folder!.parent;
        chestName = folder!.name;
      } else {
        parent = location.startsWith("~") ? location : location;
        chestName = name.trim();
      }
      if (parent.startsWith("~")) parent = await expandHome(parent);
      await api.createChest({
        parent, name: chestName, password: pw, hint: hint.trim() || null, job: job.current,
        source: mode === "protect" ? folder!.path : null, original: mode === "protect" ? original : null, open: true,
      });
      onClose();
    } catch (e) {
      setError(errMessage(e));
      setBusy(false);
      setProgress(null);
    }
  };

  const pct = progress && progress.total_bytes > 0 ? (progress.done_bytes / progress.total_bytes) * 100 : progress ? 100 : 0;
  const phaseLabel = useMemo(() => {
    if (!progress) return "Preparing…";
    if (progress.phase === "verifying") return "Verifying encrypted data…";
    return mode === "protect" ? "Encrypting your files…" : "Creating chest…";
  }, [progress, mode]);

  if (busy) {
    return (
      <Modal>
        <div className="modal-body">
          <div className="job-progress">
            <div className="big-icon">
              {progress?.phase === "verifying" ? <ShieldCheck size={34} /> : <FolderLock size={34} />}
            </div>
            <h3>{phaseLabel}</h3>
            <div className={clsx("progress", !progress && "indeterminate")}>
              <div style={{ width: `${pct}%` }} />
            </div>
            <div className="muted">
              {progress
                ? `${formatBytes(progress.done_bytes)} of ${formatBytes(progress.total_bytes)} · ${progress.done_items} of ${progress.total_items} files`
                : "Deriving a key from your password…"}
            </div>
          </div>
        </div>
        <div className="modal-foot" />
      </Modal>
    );
  }

  return (
    <Modal onClose={onClose} wide>
      <ModalHead
        icon={mode === "protect" ? <FolderLock size={20} /> : <FolderPlus size={20} />}
        title={mode === "protect" ? "Protect a folder" : "New chest"}
        sub={
          mode === "protect"
            ? "Everything inside the folder is encrypted with your password and turned into a chest."
            : "Create an empty encrypted chest. You can then drop files into it."
        }
      />
      <div className="modal-body">
        {mode === "protect" ? (
          <div className="field">
            <label>Folder</label>
            <div className="folder-pick">
              <div className="fp-icon"><FolderIcon size={40} /></div>
              <div className="fp-info">
                {folder ? (
                  <>
                    <div className="fp-name">{folder.name}</div>
                    <div className="fp-sub">
                      {tildify(folder.path)} · {folder.files} files · {formatBytes(folder.size)}
                    </div>
                  </>
                ) : (
                  <>
                    <div className="fp-name">No folder selected</div>
                    <div className="fp-sub">Choose a folder, or drag one onto the Chestlock window</div>
                  </>
                )}
              </div>
              <button className="btn" onClick={choose}>
                <FolderOpen size={14} /> {folder ? "Change…" : "Choose…"}
              </button>
            </div>
            {folderErr && <div className="error-text"><AlertTriangle size={13} /> {folderErr}</div>}
            {folder && folder.allowed && !folderErr && (
              <div className="hint">
                Will create <b>{folder.name}.chest</b> in {tildify(folder.parent)}
              </div>
            )}
          </div>
        ) : (
          <div className="two-col">
            <div className="field">
              <label>Name</label>
              <input className="input" value={name} autoFocus onChange={(e) => setName(e.target.value)} />
            </div>
            <div className="field">
              <label>Location</label>
              <div className="row">
                <input className="input grow" value={tildify(location)} readOnly onClick={choose} />
                <button className="btn" onClick={choose}>Choose…</button>
              </div>
            </div>
          </div>
        )}

        <div className="two-col">
          <div className="field">
            <label>Password</label>
            <PasswordField value={pw} onChange={setPw} autoFocus={mode === "protect"} placeholder="At least 4 characters" />
            <StrengthMeter password={pw} />
          </div>
          <div className="field">
            <label>Confirm password</label>
            <PasswordField value={pw2} onChange={setPw2} error={mismatch} placeholder="Type it again" />
            <div className="strength">
              {mismatch ? (
                <span style={{ color: "var(--danger)" }}>Passwords don't match</span>
              ) : pw2 && pw === pw2 ? (
                <span style={{ color: "var(--success)", display: "flex", gap: 4, alignItems: "center" }}><Check size={12} /> Passwords match</span>
              ) : null}
            </div>
          </div>
        </div>

        <div className="field">
          <label>Password hint <span style={{ fontWeight: 400, color: "var(--text-3)" }}>(optional, visible to anyone)</span></label>
          <input className="input" value={hint} onChange={(e) => setHint(e.target.value)} placeholder="Something only you would understand" />
        </div>

        {mode === "protect" && (
          <div className="field">
            <label>After encrypting, the original folder should be…</label>
            <div className="radio-group">
              {(
                [
                  ["trash", "Moved to the Trash", "Recommended. Empty the Trash afterwards to remove the unencrypted copy."],
                  ["delete", "Deleted permanently", "The unencrypted files are removed right after the chest is verified."],
                  ["keep", "Kept as is", "You'll have both the chest and an unencrypted copy."],
                ] as [Original, string, string][]
              ).map(([v, t, d]) => (
                <div key={v} className={clsx("radio", original === v && "on")} onClick={() => setOriginal(v)}>
                  <div className="dot" />
                  <div>
                    <b>{t}</b>
                    <small>{d}</small>
                  </div>
                </div>
              ))}
            </div>
          </div>
        )}

        <label className="check-row">
          <input type="checkbox" checked={ack} onChange={(e) => setAck(e.target.checked)} />
          <span>
            I understand there is <b>no way to recover</b> the files if I forget this password.
            {score > 0 && score < 2 && " Consider a stronger password."}
          </span>
        </label>
        {error && <div className="error-text"><AlertTriangle size={13} /> {error}</div>}
      </div>
      <div className="modal-foot">
        <button className="btn" onClick={onClose}>Cancel</button>
        <button className="btn primary" disabled={!valid} onClick={submit}>
          {mode === "protect" ? <><FolderLock size={14} /> Encrypt Folder</> : <><FolderPlus size={14} /> Create Chest</>}
        </button>
      </div>
    </Modal>
  );
}

async function expandHome(p: string): Promise<string> {
  try {
    const { homeDir } = await import("@tauri-apps/api/path");
    const home = await homeDir();
    return p.replace(/^~/, home.replace(/\/$/, ""));
  } catch {
    return p.replace(/^~/, "/Users/demo");
  }
}
