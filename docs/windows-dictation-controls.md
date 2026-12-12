# Windows dictation controls

## Quiet Voice

Use **Quiet Voice** in the tray or **Sound & Pill** settings before a recording. The tray stays open so you can see the saved On/Off state and selected preset; reopen it to verify changes made in settings. It is off by default, applies to all microphones when enabled, and only changes the next recording. It checks brief audio windows rather than rejecting a clip by overall loudness, keeps the original edges, and applies bounded gain locally before upload. It does not run a continuous denoiser or improve audio the microphone never captured. In quiet rooms, compare Standard and Quiet Voice on the same soft sentence; also try a long pause and make sure fan/keyboard noise is not recognized as speech.

The default input is **Built-in mic (preferred)**. Spitit selects a likely built-in endpoint by its Windows label (for example, Microphone Array), falling back to **System default** if there is no recognizable candidate. Windows does not offer a universal “near the camera” label; under System settings, explicitly select the mic if the guessed endpoint isn't the one you expect.

## Shortcut conflict guide

These are qualitative risks, **not measured probabilities**. Conflicts depend on the active app and keyboard layout. Spitit does not suppress or remap native modifiers. **Toggle** is best when you need to type, switch windows, or scroll: release the keys once recording starts. The trigger press itself can still overlap an app shortcut.

| Existing shortcut | While held | On the trigger press | Hold conflict risk |
| --- | --- | --- | --- |
| Alt + Space | Adding Tab can invoke Windows app switching; Alt can invoke menus | Windows window menu, or a remapped launcher | High |
| Alt + Left Shift | Adding Tab can invoke backwards app switching; Shift can affect selection | Alt+Shift can switch keyboard layouts | High |
| Ctrl + Shift | Ctrl+wheel can zoom; Ctrl+Shift+Tab can navigate back; Ctrl+Shift+Esc opens Task Manager | Some systems switch keyboard layouts | High |
| Right Alt | May act like Alt or AltGr, depending on layout | Can interfere with AltGr symbol entry | Layout dependent; avoid for AltGr users |
| Ctrl + Alt + Space | Ctrl can change scrolling, while Ctrl+Alt modifies other chords | Can overlap app- or accessibility-defined shortcuts; not conflict-free | High |
| Left Ctrl + Space | Ctrl+wheel can zoom; Ctrl+Tab can switch tabs | Some editors use it for completions; some IMEs use it for input | Medium |

References: [Windows shortcuts](https://support.microsoft.com/en-us/accessibility/windows/keyboard-shortcuts-in-windows), [Windows keyboard tips](https://support.microsoft.com/en-us/windows/hardware/input-devices/windows-keyboard-tips-and-tricks), and [keyboard layout switching](https://support.microsoft.com/en-us/office/languages/switch-between-languages-using-the-language-bar).

## Pill and paste routing

Escape belongs to the foreground app. Hover the recording pill to reveal the red cancel button. Cancel before transcription starts to discard the recording without uploading, saving, or copying it. The compact pill does not activate its window; while transcribing it ignores mouse input. An expanded error shows what happened and the available actions. **Retry** is manual, reuses the saved work, and copies the result instead of stealing focus. Auto-paste on the first successful attempt targets the **original window**, using that window's current field (including a different tab in the same browser window). If Windows cannot safely activate the original target, the text remains on the clipboard. No browser content or accessibility field text is read.

## Formatted English

Raw passes through the English transcript without a cleanup stage. English presets translate when Whisper detects non-English speech or outputs Hindi script; detection cannot reliably identify all Romanized Hindi embedded in an otherwise English clip. Hinglish keeps its preset selected when a clip is wholly English. Formatted adds a text-only cleanup call for fillers, punctuation, clear self-corrections, and lists. Explicit commands distinguish parentheses `( )`, square brackets `[ ]`, curly braces `{ }`, and angle brackets `< >`; bare “open bracket” is treated as a parenthesis. Formatted uses plain text and does not read surrounding text. If formatting fails, choose **Copy raw** or **Retry**. A failed text stage never resends audio. English formatting and conditional translation share Groq text-model quota with Hinglish romanization. See [Wispr Flow's public Smart Formatting and Backtrack guide](https://docs.wisprflow.ai/articles/5373093536-how-do-i-use-smart-formatting-and-backtrack) for the interaction reference; Spitit does not use Flow's private implementation.

## Fn feasibility (research only)

[Microsoft PowerToys documentation](https://learn.microsoft.com/en-us/windows/powertoys/keyboard-manager) says the physical Fn key cannot be remapped in most cases, whereas F1–F24 can. On many keyboards the firmware handles Fn and Windows sees only the resulting function key or media action. A Windows app can test whether a specific key combination produces a recognizable event, but a missing event cannot distinguish an absent Fn key from one handled by firmware. No Fn binding, detector, or driver has been added. For future testing: which laptop/keyboard models matter, do the top-row keys currently emit F1–F12 or media controls, and would a normal Windows-visible function-key chord be acceptable instead of physical Fn?

## First-dictation regression check (3.0.3 candidate)

1. Quit every running Spitit instance from its tray menu, then launch the commit-labeled test executable. Check the dashboard says `v3.0.3`. Ensure Auto-Paste is on.
2. Open a fresh Notepad window, click the editor once, and dictate without clicking again. Check that the pill never takes the caret and the first transcript pastes once. Repeat after a fresh launch and in your original app/text field.
3. Repeat with Hold and Toggle. Change tabs or fields inside the original browser window during processing; paste should go to its current field. In a separate run, switch to a different window before completion; it should remain active and receive no keystrokes. Ctrl+V manually should retrieve the result.
4. If it fails, capture the exact pill message, app name, whether the caret stayed visible, and the shortcut/mode. Do not send your Groq key or private transcript.

The original foreground window is captured by the shortcut hook. Icon/executable lookup only determines the label and cannot invalidate the paste destination. The pill is shown without activation. The in-app Sandbox previews the latest transcript; use another app for a real auto-paste test.
