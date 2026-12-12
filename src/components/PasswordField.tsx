import { Eye, EyeOff } from "lucide-react";
import { useState, forwardRef } from "react";
import { passwordScore } from "../util";

interface Props {
  value: string;
  onChange: (v: string) => void;
  placeholder?: string;
  autoFocus?: boolean;
  error?: boolean;
  className?: string;
  leading?: React.ReactNode;
  disabled?: boolean;
}

export const PasswordField = forwardRef<HTMLInputElement, Props>(function PasswordField(
  { value, onChange, placeholder, autoFocus, error, className, leading, disabled },
  ref,
) {
  const [show, setShow] = useState(false);
  return (
    <div className="input-wrap">
      {leading}
      <input
        ref={ref}
        className={`input ${error ? "error" : ""} ${className ?? ""}`}
        type={show ? "text" : "password"}
        value={value}
        placeholder={placeholder}
        autoFocus={autoFocus}
        disabled={disabled}
        spellCheck={false}
        autoComplete="off"
        autoCorrect="off"
        autoCapitalize="off"
        onChange={(e) => onChange(e.target.value)}
      />
      <button type="button" tabIndex={-1} className="icon-btn" onClick={() => setShow((s) => !s)} aria-label={show ? "Hide password" : "Show password"}>
        {show ? <EyeOff size={15} /> : <Eye size={15} />}
      </button>
    </div>
  );
});

export function StrengthMeter({ password }: { password: string }) {
  const { score, label } = passwordScore(password);
  return (
    <div className={`strength s${score}`}>
      <div className="bars">
        <span /><span /><span /><span />
      </div>
      <span style={{ width: 52, textAlign: "right" }}>{label}</span>
    </div>
  );
}

export function Switch({ on, onChange, disabled }: { on: boolean; onChange: (v: boolean) => void; disabled?: boolean }) {
  return <button type="button" className={`switch ${on ? "on" : ""}`} disabled={disabled} onClick={() => onChange(!on)} role="switch" aria-checked={on} />;
}
