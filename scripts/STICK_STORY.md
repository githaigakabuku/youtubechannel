# Stick-figure story mode

An original procedural character rig integrated with the existing documentary
producer, Director Mode and the private YouCash MCP. It does not use the
reference creator's artwork, script, audio or characters.

Install Pillow in the same Python environment that starts Studio (your Piper
environment is recommended): `python -m pip install pillow`. No GPU needed.
Choose **Stick-figure story** under Visual movement, then import a plan such as
`scripts/example-stick-story.json`. Each scene needs a `storyboard` array of
1–40 shots. Each has two required fields:
- setting: home, street, cafe, park, bedroom
- action: alone, phone, talk, confront, leave, cry, walk, meet, hug, hold_hands

Optional fields: `companion` is `partner` (teal) or `friend` (purple). The protagonist remains orange. `cue` is the one-based spoken chunk index; start at 1 and increase strictly on every shot or omit on all shots. Shots follow measured speech cue boundaries, quantized to the global visual beat; they are not word-aligned. For an example see `scripts/example-stick-story-minute.json`.

The updated rig adds distinct silhouettes, hair, expressions, tears, walking, shoes, more detailed sets and imperfect but expressive original character actions. Backgrounds are cached in memory.

The narration clock remains the existing producer's; rendered frames follow
the existing global beat/layout windows. 12 animated frames/second at 24 FPS
(10 at 30 FPS; 1 for review), upscaled to 720p. The lower caption area is
reserved for the existing Studio export; the producer writes timed SRT.
No unbounded PNG sequences are stored: frames are piped into FFmpeg and the
existing chapter cache handles completed scenes. Low-resource cloud default:
one worker, 24 FPS, and 3s/20s rhythm. Workload performance must be benchmarked
on the actual cloud server.

Fictional scenarios should be labeled as fiction; no fake personal testimony
or fabricated sources. Use original stories and genuine user approvals.

CLI smoke test (Flite only for testing; use Piper for production):
```bash
python3 scripts/produce_documentary.py --plan scripts/example-stick-story.json \
  --output-dir workspace/inbox/stick-test --visual-mode stick --voice flite --fps 24 --zip
```
Existing Studio approval and publishing workflow remains unchanged. The
MCP's `director_create` tool accepts `visual_mode: "stick"`; save the plan
with the storyboard schema above, preview, approve the exact plan, render,
register, approve rights/export in Studio and schedule as before.

For a short, animated caption review copy (approximate phrase timings, not
word alignment), preserve the clean master and use:

```bash
python3 scripts/story_caption_preview.py --master workspace/inbox/stick-test/documentary.mp4 \
  --captions workspace/inbox/stick-test/documentary.srt \
  --output workspace/inbox/stick-test/review.mp4 --fiction
```

## Cinematic mode

The existing stick visual mode now optionally accepts mood, camera and emotion per shot. The global beat clock still controls cuts and layout changes; cameras smoothly move inside each beat. The protagonist keeps their established colors, and companion "support" is a separate blue character. New actions: wait, sit, pack, draw. Moods: auto, warm, cold, overcast, night, rain, golden. Cameras: auto, wide, medium, close, two_shot, detail, pan. Emotions: auto, calm, happy, sad, shocked, angry, worried, relieved. Phone inserts are original graphic notifications. All values are validated. The renderer retains the exact existing Piper narration, chapter cache, and publishing approval workflow.

Five-minute story plan: `scripts/example-stick-story-five-minute.json` (1,141 words; target 300 seconds; actual natural voice duration must be verified). Render using your existing Piper environment:

```bash
python3 scripts/produce_documentary.py --plan scripts/example-stick-story-five-minute.json \\
 --output-dir workspace/inbox/cinematic-five --visual-mode stick --voice piper \\
 --piper-model "$YOUCASH_PIPER_MODEL" --fps 24 --workers 2 \\
 --max-tempo-deviation .10 --zip
python3 scripts/story_caption_preview.py --master workspace/inbox/cinematic-five/documentary.mp4 \\
 --captions workspace/inbox/cinematic-five/documentary.srt --output workspace/inbox/cinematic-five/review.mp4 --fiction
```

If the natural speech exceeds the tolerance, adjust narration length instead of forcing tempo. The completed render and captioned review are separate. Do not double-burn captions.
