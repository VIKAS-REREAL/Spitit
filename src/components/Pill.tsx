import React, { useState, useEffect } from "react";
import { QUICK_PRESETS, presetName } from "../dictationPresets";
import "./Pill.css";

function Cross() {
  return <svg width="11" height="11" viewBox="0 0 12 12" fill="none" aria-hidden="true"><path d="m3 3 6 6M9 3 3 9" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" /></svg>;
}

export type PillState = "hidden" | "recording" | "silent" | "processing" | "done" | "error" | "cancelled";

interface PillProps {
  state: PillState;
  micBands?: readonly number[]; // microphone energy, low to high
  wordCount?: number;
  copiedOnly?: boolean;
  errorMessage?: string;
  errorDetail?: string;
  nextPreset?: string;
  onPreset?: (preset: string) => void;
  onCopyRaw?: () => void;
  onCancel?: () => void;
  countdownRemaining?: number | null; // e.g. 10..1 seconds in last 10s
  appName?: string;
  appIconUrl?: string | null;
  enableEdgeAnimation?: boolean;
  onMouseDownDrag?: (e: React.MouseEvent) => void;
  onClickError?: () => void;
  retrySeconds?: number | null;
  onRetry?: () => void;
  onDismiss?: () => void;
}

export const Pill: React.FC<PillProps> = ({
  state,
  micBands = [],
  wordCount = 0,
  copiedOnly = false,
  errorMessage = "Dictation error",
  errorDetail,
  nextPreset,
  onPreset,
  onCopyRaw,
  onCancel,
  countdownRemaining = null,
  appName = "Active App",
  appIconUrl,
  enableEdgeAnimation = true,
  onMouseDownDrag,
  onClickError,
  retrySeconds = null,
  onRetry,
  onDismiss,
}) => {
  const [durationSec, setDurationSec] = useState(0);
  const [slow, setSlow] = useState(false);
  useEffect(() => {
    setSlow(false);
    if (state !== "processing") return;
    const timer = setTimeout(() => setSlow(true), 3500);
    return () => clearTimeout(timer);
  }, [state]);
  const [presetOpen, setPresetOpen] = useState(false);
  useEffect(() => { setPresetOpen(false); }, [state, errorMessage]);

  // Live timer during recording
  useEffect(() => {
    if (state !== "recording") {
      setDurationSec(0);
      return;
    }
    setDurationSec(0);
    const startTs = Date.now();
    const timer = setInterval(() => {
      setDurationSec(Math.floor((Date.now() - startTs) / 1000));
    }, 500);
    return () => clearInterval(timer);
  }, [state]);

  const formatTimer = (s: number) => {
    const min = Math.floor(s / 60);
    const sec = s % 60;
    return `${min}:${sec < 10 ? "0" : ""}${sec}`;
  };

  const [brokenIcon, setBrokenIcon] = useState<string | null>(null);
  const renderAppIcon = () => {
    if (appIconUrl && appIconUrl !== brokenIcon) {
      return <img src={appIconUrl} alt={appName} title={appName} className="pill-app-icon"
        onError={() => setBrokenIcon(appIconUrl)} draggable={false} />;
    }
    const hue = Array.from(appName).reduce((hash, char) => (hash * 31 + char.charCodeAt(0)) % 360, 0);
    return <span className="pill-app-icon-wrap" title={appName} aria-label={appName}
      style={{ backgroundColor: `hsl(${hue} 45% 34%)` }}>
      {appName.trim().slice(0, 1).toUpperCase() || "?"}
    </span>;
  };

  const beamClass = state === "recording" && enableEdgeAnimation ? "has-beam" : "";

  return (
    <div
      className="pill-container"
      onDoubleClick={(e) => {
        e.preventDefault();
        e.stopPropagation();
      }}
      onContextMenu={(e) => e.preventDefault()}
    >
      <div
        className={`pill-capsule ${state} ${beamClass}`}
        onMouseDown={(e) => {
          if ((state === "recording" || state === "done") && !(e.target as Element).closest("button")) onMouseDownDrag?.(e);
        }}
      >
        {/* Rotating Light Beam Container (Section 4.1) */}
        {state === "recording" && enableEdgeAnimation && (
          <div
            className="pill-edge-beam-layer"
            style={{ opacity: 0.75 + Math.max(0, ...micBands) * 0.25 }}
          />
        )}

        {/* State 1: Active Recording (DISPLAY ONLY: App Icon | Reactive Waves | Live Timer) */}
        {state === "recording" && (
          <div className="pill-record-content">
            {renderAppIcon()}

            <div className="pill-wave-wrap">
              {Array.from({ length: 5 }, (_, i) => {
                const energy = Math.max(0, Math.min(1, micBands[i] ?? 0));
                return <span key={i} className="pill-wave-bar"
                  style={{ height: `${2.5 + energy * 15}px`, opacity: 0.48 + energy * 0.52 }} />;
              })}
            </div>

            <span className={`pill-timer ${countdownRemaining !== null ? "countdown" : ""}`}>
              {countdownRemaining !== null ? `${countdownRemaining}s` : formatTimer(durationSec)}
            </span>
            <div className="pill-cancel-slot">
              <button type="button" className="pill-cancel-button" onClick={onCancel}
                title="Cancel without sending audio" aria-label="Cancel recording"><Cross /></button>
            </div>
          </div>
        )}

        {/* State 2: Silent listening */}
        {state === "silent" && (
          <>
            <div className="pill-record-dot amber">
              <span className="pill-dot-inner amber" />
            </div>
            <div className="pill-dots-wrap">
              <span className="pill-static-dot" />
              <span className="pill-static-dot" />
              <span className="pill-static-dot" />
            </div>
            <span className="pill-timer">{formatTimer(durationSec)}</span>
          </>
        )}

        {/* State 3: Processing / Transcribing */}
        {state === "processing" && (
          <div className="pill-center-status pill-progress" role="status">
            <span className="pill-progress-bars" aria-hidden="true"><i /><i /><i /></span>
            <span key={String(slow)} className="pill-status-label">{slow ? "Still working…" : "Transcribing…"}</span>
          </div>
        )}

        {/* State 4: Transcription Done (Tick + Word count) */}
        {state === "done" && (
          <div className="pill-center-status pill-complete" role="status">
            <div className="pill-badge-done">
              <svg
                width="11"
                height="11"
                viewBox="0 0 24 24"
                fill="none"
                stroke="#34C759"
                strokeWidth="3.5"
                strokeLinecap="round"
                strokeLinejoin="round"
              >
                <polyline points="20 6 9 17 4 12" />
              </svg>
            </div>
            <span className="pill-words-label">{copiedOnly ? "Copied" : `${wordCount} words`}</span>
          </div>
        )}

        {/* State 5: Specific Honest Error */}
        {state === "error" && (
          <div className="pill-error-panel" role="alert">
            <div className="pill-error-header">
              <strong>{errorMessage}</strong>
              <button type="button" className="pill-dismiss" onClick={onDismiss}
                title="Close and discard any saved clip" aria-label="Dismiss error"><Cross /></button>
            </div>
            <p>{errorDetail}</p>
            <div className="pill-error-actions">
              {retrySeconds !== null && (
                <button type="button" className="pill-retry" onClick={onRetry} disabled={retrySeconds > 0}>
                  {retrySeconds > 0 ? `Retry in ${formatTimer(retrySeconds)}` : "Retry"}
                </button>
              )}
              {onCopyRaw && <button type="button" onClick={onCopyRaw}>Copy raw</button>}
              {onClickError && <button type="button" onClick={onClickError}>Open settings</button>}
              {onPreset && <button type="button" className="pill-preset-toggle" aria-expanded={presetOpen}
                onClick={() => setPresetOpen(!presetOpen)}>Next preset <span aria-hidden="true">⌄</span></button>}

            </div>
            {onPreset && presetOpen && <div className="pill-preset-list" role="group" aria-label={`Preset for next dictation. Current: ${presetName(nextPreset ?? "en")}`}>
              {QUICK_PRESETS.map((preset) => <button type="button" key={preset.id}
                aria-pressed={preset.id === nextPreset} onClick={() => { onPreset(preset.id); setPresetOpen(false); }}>
                {preset.name}
              </button>)}
            </div>}

          </div>
        )}

        {/* State 6: Cancelled */}
        {state === "cancelled" && (
          <div className="pill-center-status">
            <span className="pill-cancelled-label">Cancelled</span>
          </div>
        )}
      </div>
    </div>
  );
};

export default Pill;
