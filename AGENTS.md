# Agent instructions

Before changing video-production behavior, read [the video workflow](docs/video-workflow.md) and check the implementation to distinguish current features from requested future work. Preserve the local-first workflow, explicit rights review, editable drafts, and human approval before export.

Before changing hosted-model configuration or orchestration, read [the free-model trial notes](docs/freetrial.md) and the role instructions under `agents/shorts/`. Never ask users to paste API keys into chat, commit keys, store them in browser storage, or describe a provider/model as free without checking its current limits and terms.

Agent instruction files are runtime-loaded from `agents/shorts/`; keep their output contract aligned with the provider JSON schemas and validate all model output before it affects saved project data. API keys stay in server memory only. Keep rights decisions, timeline edits, render approval, and publishing under human control.

Keep changes narrow, preserve existing behavior, and run the relevant checks from `README.md`. Do not claim that a documented workflow is implemented until it has been built and verified.
