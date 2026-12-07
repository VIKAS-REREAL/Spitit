# Dictation reliability and provider limits

## What happens at 90 seconds?

Spitit stops capturing and submits the same recording it would submit if you released the shortcut. It does not roll into another recording: release and press again. If a target window can't accept auto-paste, the transcript remains on the clipboard when copying succeeds. If a provider request fails, the pill's **Retry** button reuses the captured clip and copies successful output instead of pasting into a potentially stale window. **×** discards the retained clip. One submission is held in RAM only; it isn't a durable backup and is replaced by the next submitted dictation. A `429` shows the provider's `Retry-After` delay (or a local 30-second cooldown if none is provided); no requests are retried automatically. New recordings are blocked during the displayed cooldown while that failed clip is retained.

## Groq free-tier planning (December 2026)

Groq's [official rate limits](https://console.groq.com/docs/rate-limits) list **20 requests/minute, 2,000 requests/day, 7,200 audio seconds/hour, and 28,800 audio seconds/day** for Whisper Large V3 Turbo. Your [organization limits](https://console.groq.com/settings/limits) are authoritative; usage by other apps on the same organization also counts. The [speech-to-text docs](https://console.groq.com/docs/speech-to-text) document a **10-second minimum billed length**, but do not say the audio-second quota uses that billing minimum. The table uses `max(10 seconds, uploaded duration)` as a conservative planning assumption. A 20-request minute can still be the first limit in any row, especially with shared usage.

| Typical clip sent to Groq | Budget per clip | Hour ceiling | Day ceiling | Daily clip count at 80% of quota¹ |
| --- | ---: | ---: | ---: | ---: |
| 5 seconds | 10 seconds | 720 | 2,000 | 1,600 |
| 15 seconds | 15 seconds | 480 | 1,920 | 1,536 |
| 30 seconds | 30 seconds | 240 | 960 | 768 |
| 90 seconds | 90 seconds | 80 | 320 | 256 |

¹ The target uses at most **80% of the listed daily quota**, leaving around 20% unused. These are quota ceilings and planning scenarios, **not probabilities** or achievable speech rates: one person cannot record 80 uninterrupted 90-second clips in a clock hour. For a typical day of 200 clips at 12 seconds each, budget 2,400 uploaded audio seconds (8.3% of daily audio quota) and 200 requests (10% of daily requests), before retries and other usage. Trimming saves actual uploaded silence (for example, trimming 30 seconds to 20 saves 10 seconds of uploaded audio); for clips shorter than 10 seconds it won't reduce the documented billing minimum. No probability of a `429` can be estimated without usage and concurrency data. Avoid bursts and check the organization dashboard before large sessions.

When Whisper returns non-Roman text in Hinglish mode, Spitit adds one `openai/gpt-oss-20b` call after Whisper, with **separate request and token quotas**. The same Groq limits page lists 30 RPM / 1,000 RPD / 8,000 TPM / 200,000 TPD for that model; longer transcripts and reasoning tokens can make the token quota the first constraint. If only this stage fails, retry reuses the transcript without re-uploading audio. The legacy Llama IDs were [deprecated on the free and developer tiers](https://console.groq.com/docs/deprecations).

## Roman Hinglish: what this changes, and what to evaluate

Spitit asks Whisper to **transcribe**, not translate, with language detection to accommodate English-only clips in this preset. It leaves already-Roman output alone; otherwise it asks the text model for everyday Roman Hindi, preserving English words, names, and numbers. For example: `Aaj shaam ki meeting cancel mat karna.` It won't silently paste Devanagari if the Roman conversion fails. The script check catches script/format problems, not mistranscriptions or accidental English translations. A second text model cannot recover speech that Whisper misheard. Roman spelling also varies (`kyu` vs `kyun`), so preference examples are useful.

[Sarvam Saaras v4 `translit`](https://docs.sarvam.ai/api/api-guides-tutorials/speech-to-text/how-to/select-output-mode) is a hosted option worth comparing on short clips. Its `codemix` mode leaves Hindi in native script, so that is not the right option. Its [synchronous REST endpoint](https://docs.sarvam.ai/api/getting-started/building-for-india) handles up to 30 seconds; Spitit would need streaming or batch support for 90-second sessions.

A local Roman model such as [Oriserve Whisper-Hindi2Hinglish Swift/Prime](https://github.com/OriserveAI/Whisper-Hindi2Hinglish) is worth an A/B test if the two-stage path mishears code-switches. It avoids the second cloud request, but would require packaging a local runtime/weights or hosting it. Evaluate real clips with Hindi-only, English-only, code-switches inside a sentence, Indian names, jargon, numbers, and pauses; include a full 90-second clip. Score whether words, language choice, names, and Roman spelling match the speaker's intent separately.

## Can Cloudflare help?

Yes, as an **optional fallback for speech recognition**. [Workers AI pricing](https://developers.cloudflare.com/workers-ai/platform/pricing/) lists 10,000 free Neurons/day across the account, reset at 00:00 UTC (05:30 IST), and 46.63 Neurons per audio minute for Whisper Large V3 Turbo. That is roughly **214 minutes/day**, assuming the account spends its entire allocation on that model. The [model endpoint](https://developers.cloudflare.com/workers-ai/models/whisper-large-v3-turbo/) provides language hints and a voice-activity filter, but it's still Whisper Turbo: it is not a direct Roman Hinglish engine, and a Whisper-only fallback wouldn't help when the separate Roman conversion quota is exhausted. No Cloudflare calls are enabled. A future fallback should be opt-in because it sends audio to a second provider; it should have its own securely stored token and disclose which provider processed the recording.

## Windows verification checklist

- Hold: tap below the configured threshold (no pill or upload), then hold and release above it (one upload).
- Toggle: hold the first press long enough for keyboard repeat (no second trigger); release, then press again to stop.
- Record to 90 seconds while holding, then release during or after processing. Verify one request, no second recording, and either a paste or a clipboard-only success message. Repeat with Toggle.
- Disconnect before submission or simulate `429` with `Retry-After`: verify the pill exits Transcribing, shows the correct message/countdown, and retries only after a click. Close the original target window before retry and verify no auto-paste occurs.
- In Hinglish mode, check spoken Hindi and actual English words are both written in Roman letters. Simulate a chat-only `429` and verify Retry does not issue a second Whisper request.
- Test quiet speech, loud speech, pauses, and clips ending in an intentional “thank you.” During silence the five bars should settle; bass and higher-pitched detail should move different bars.
- Check classic (AND mask), monochrome, packaged Windows apps, and browser windows. The pill shows native app icons or an initial; it doesn't inspect browser databases or fetch website favicons.
