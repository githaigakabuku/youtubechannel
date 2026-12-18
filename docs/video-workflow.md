# Video workflow brief

This document records the requested workflow and its current implementation status.

## Shorts: English transcript to reviewed render

1. Select an authorized source from a trusted local folder. Keep the source in place.
2. Use a creator-provided transcript or subtitle file as the source of truth when one is supplied. Otherwise transcribe locally. The requested default output language is English; preserve source timestamps and do not silently invent or rewrite dialogue. Make translation an explicit option for non-English speech.
3. Generate editable caption cues from the chosen transcript, aligned to speech and split at natural phrase boundaries.
4. Apply the requested “neon caption” treatment as an editable preset: readable mobile-sized lettering, high-contrast outline/shadow, and restrained neon accent/highlighting. Preview it against the footage and move it to avoid faces, actions, and platform controls.
5. Show an original hook for the first three seconds. The requested treatment is a white hook panel with black lettering, positioned at the top inside the safe area. Keep the `POV:` wording editable; do not copy dialogue or imply something the clip does not support. Remove or transition the hook after three seconds.
6. If requested, start the selected music after the hook. Keep speech intelligible and mix music below voice. “Trending” is not a rights clearance: only use audio the creator owns, has licensed for the intended use, or can select through a platform feature whose terms permit that use. Record the source and permission; do not fetch or download trending tracks automatically.
7. Render a draft, preview the complete export, verify captions/audio/framing and rights, and require explicit human approval. Never auto-publish.

**Implemented:** the renderer shows the hook in a white panel with black text at the top for the first three seconds, applies a purple/cyan outline treatment to captions, and delays the selected rights-approved music bed until after the hook. These are renderer defaults, not user-selectable style presets. Music remains optional and is never discovered or downloaded automatically.

**Still to implement:** importing a supplied transcript directly into source analysis (the editor's SRT import is separate), selecting/forcing English transcription or translation, making the neon treatment configurable, and choosing a trending track through a rights-permitted source. Do not silently translate a transcript or treat trend popularity as permission.

## Long-form YouTube video

Treat long-form as a separate output workflow, not an extension of the current Short duration control. The current project timeline is limited to 20–180 seconds and renders 1080 × 1920 vertical video.

Future long-form work should:

- use the supplied transcript when available, otherwise transcribe locally; keep timestamps and speaker turns where possible;
- create an editable English outline/script from selected, rights-cleared source material, with factual claims and quotations reviewable by the creator;
- provide a horizontal 16:9 output profile and configurable duration, scene sequence, voice-over, captions, and audio mix;
- support resumable jobs, checkpoints, and a measured disk/RAM budget for long sources;
- retain per-asset rights checks, music permission checks, full-preview review, and explicit approval before export;
- benchmark the chosen local or hosted model and renderer on representative footage before promising duration, cost, or throughput.

Do not treat AI-generated narration, subtitles, or edits as rights clearance, factual verification, or evidence that reused footage qualifies for monetization.
