# Preserve a finished cinematic master while changing its narrator

This is a local, review-only utility for original or rights-cleared masters.
It uses the exact input video packets without re-encoding, including any
burned-in captions, and replaces the old audio with new Piper speech.
Use the original full-sentence SRT; do not use the short animated phrase SRT.

From the repository root, after activating the environment containing Piper:

```bash
export YOUCASH_PIPER_MODEL="$HOME/voices/en_GB-northern_english_male-medium.onnx"
python3 scripts/revoice_master.py \
  --video "workspace/inbox/resolutions/Real Questions - Resolutions - Cinematic Edit.mp4" \
  --captions workspace/inbox/resolutions/captions.srt \
  --output workspace/inbox/resolutions/Resolutions-Piper.mp4
```

The corresponding `.onnx.json` must be installed beside the model. Use only a
voice licensed for your intended use. The utility loads Piper once, synthesizes
one sentence at a time, fits each utterance to the original cue interval
without cutting speech, and pads any unused time. It aborts instead of
overwriting the source or silently speeding speech beyond 1.35x. When a
sentence does not fit, rerender the story around the natural narration, or
deliberately increase `--max-tempo` up to 1.50 after reviewing pacing.
Existing in-sentence phrase timings remain estimates. Review every caption and
sentence before publishing; this is not automatic word-level alignment.
The video packet hash and duration are verified. No automated rights approval,
upload, schedule or publication happens here.

To send the reviewed master into the normal Studio workflow, use the existing
`register_master` helper with the episode plan and an empty caption list (the
captions are already embedded). Studio still requires rights review, final
render and explicit approval before delivery. That render adds its opening
hook; review whether it covers any original text. For the exact unchanged
packet stream without this additional render, manually upload the reviewed
MP4 in YouTube Studio.
