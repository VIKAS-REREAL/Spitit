# Pill and first-run QA

## What we borrowed, and what we did not

- [Raycast Dictation](https://manual.raycast.com/ai/dictation) separates permission, input and shortcut setup. Spitit uses a short sequence, with specific Windows privacy controls rather than macOS permissions.
- [Wispr Flow’s first dictation](https://docs.wisprflow.ai/articles/6409258247-starting-your-first-dictation) ends with a real sample. Spitit uses its actual hotkey and Groq pipeline in the setup window with a preview-only destination; it never fakes a successful recording. There is an explicit skip, no new account beyond the Groq key, and no microphone activation merely for viewing setup.
- “R-Tech” could not be matched confidently to a particular product. The implemented flow is not a claim about that product.

## Windows release-candidate checks

1. On a new Windows profile, launch once. Use **Set up later** and relaunch: the wizard should not repeat. Reopen from **System → Setup guide**. Verify an upgraded profile with existing preferences starts normally. On another clean profile verify wrong/rejected key, a valid test key, privacy settings, input refresh, Hold and Toggle, and a successful practice transcript. Run practice once with the physical shortcut and once with Record test → Stop & transcribe. Practice should not replace the clipboard or add history/stats.
2. Start a recording in Notepad. Hover: the cancel area expands, the SVG X is centered and shows a hand cursor. Drag the capsule from its body; the original editor stays active. Clicking only the X cancels without uploading, and the control never starts a drag.
3. Turn off **Microphone access** in Windows Privacy settings. The expanded pill should name the problem and offer **Open settings**, with no preset menu. Click X: the compact ghost should not remain. Turn the mic back on; the next recording should work. Repeat for the desktop apps switch. Open a conversion-related error and check the custom preset selector applies only to the next new recording, not Retry.
4. On an error, do nothing for a few seconds: it stays open. Click outside once within 1.8 s: it stays open. A new click outside after 1.8 s hides it without taking focus or explicitly discarding the recoverable clip. An inside click must not dismiss it. The observer is active only while the error is displayed and does not consume clicks.
5. Use two monitors, including a different DPI or a display to the left of primary. Dictate on each; the pill should appear on the starting app’s display. Drag it to a distinct location on each monitor, then start another dictation and check its saved position. Unplug/reconnect a monitor and check that the pill remains on-screen. Long recording should show the final countdown where the session started.
6. Open the custom tray menu and inspect clipping, edges and hover states at 100%/150% scaling. Confirm the app’s privacy link opens the public privacy document and the System page contains no general download link. Both Store and portable builds have the same navigation.

Automated builds and DOM mocks cannot verify native Windows input, monitor geometry, cursor, or Groq account behavior. No previous public release is overwritten by this test build.

Automated UI smoke (Bash): `npm run build && npm install --prefix /tmp/spitit-qa jsdom@26 && NODE_PATH=/tmp/spitit-qa/node_modules node docs/qa/pill-onboarding-smoke.cjs`. Covers drag-vs-cancel routing, centered SVG markup, microphone actions, dropdown gating, click-away grace and held-click behavior, manual dismissal, and the setup wizard’s mocked practice result.

## Slow connection, key reveal, and physical Fn

- References: Wispr Flow’s [desktop bar](https://docs.wisprflow.ai/articles/1790396454-move-and-dock-the-flow-bar-on-desktop) separates recording and processing; its [timing guide](https://docs.wisprflow.ai/articles/4841123325-longer-dictation-sessions-now-up-to-20-minutes) describes a delay notice at four seconds. No official desktop UI source was found. Spitit uses its own yellow accent, compact footprint and CSS motion rather than copying assets or changing provider behavior.
- On Windows, release Hold (and stop Toggle) on a slow connection. “Transcribing…” should appear immediately; after 3.5 seconds “Still working…” should persist until completion or an actionable failure. Also test a fast result, Retry, a timeout, quick consecutive clips, and Windows reduced motion. The pill must not activate or move the paste destination; its compact area can take mouse hits while visible (avoiding the WebView click-through style toggle during processing).
- In API Key settings, click Show with no draft. The saved value appears in the input only on explicit reveal. Check Hide, window blur, changing tabs and the 15-second expiry. An unsaved draft takes precedence, and Test Connection does not reveal the saved key.
- In Dictation, focus **Check physical Fn** and press only the dedicated bottom-row Fn key. This check reports only whether the focused webview sees `Fn`. It does not bind keys or test vendor HID signals. Microsoft [documents](https://learn.microsoft.com/en-us/windows/powertoys/keyboard-manager) that Fn is generally not remappable. Ask for the exact system or keyboard model for device-specific follow-up. Do not substitute top-row keys.
