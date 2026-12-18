# Free hosted-model trial research

**Checked:** 17 December 2026. Free tiers, model availability, region eligibility, and quotas change; check the linked provider dashboard before each trial. This is research, not a guarantee of current account eligibility.

## Short answer

The most direct place to try a hosted model without adding API billing is Google's Gemini API through Google AI Studio. Google currently documents a Free tier with free input and output tokens for selected models. Create a key in [Google AI Studio](https://aistudio.google.com/) and check that model's live quota in the [AI Studio rate-limit dashboard](https://aistudio.google.com/rate-limit).

This does **not** promise one million free input tokens plus one million free output tokens. A model's context-window size, a per-minute quota, a per-day quota, and an account's aggregate free allowance are different things. Google says limits vary by model and project and can change with account status. Use the dashboard's active limits, not a claimed universal token allowance.

## Provider comparison

| Provider | What the official docs say | Practical notes |
|---|---|---|
| **Google Gemini API / AI Studio** | Selected models have free input and output tokens. Limits are model- and project-specific, measured by RPM, input TPM, and RPD; the current values are shown in AI Studio. | Best first trial for prompt/script work if an eligible free model and region are available. The unpaid-service terms allow Google to use submitted content to improve products, and human reviewers may process it. Do not send sensitive, confidential, or personal transcripts. |
| **GroqCloud** | The official rate-limit page lists model-specific caps, including `openai/gpt-oss-120b` at 8,000 TPM and 200,000 TPD in its current table; actual limits are account-specific and visible in the console. | Useful for fast, short transcript-window analysis where the selected model is available. The published table is not a promise of one million tokens per day. Check the console and plan details for the account before use. |
| **OpenRouter free models** | Requests using free model variants have a daily request cap; the official FAQ states 50 free-model API requests/day unless the account has purchased at least $10 in credits, in which case the limit is 1,000/day. Free model IDs and provider availability can change. | Can try models through one API, but the limit is requests, not a guaranteed free million-token allowance. Do not buy credits just to raise a free-request cap if the goal is no spending. |
| **OpenAI API** | API billing is separate from ChatGPT. OpenAI documents free API credits for eligible Pro/Business subscribers; a ChatGPT Free account should not be assumed to include API credit. | The existing YouCash provider adapter is OpenAI-specific. An OpenAI key is not a Gemini, Groq, or OpenRouter key. |

## Privacy and account cautions

- Read the provider's current terms before sending any transcript. Unpaid Gemini service content may be used to improve Google's products and may be reviewed by humans. Use only material you are comfortable sharing under those terms and have permission to process.
- Do not paste API keys into chat, commit them, or put them in the project docs. Use a provider's secure key manager or a local environment variable. Revoke a key if it is exposed.
- A YouCash per-job cost estimate is not a provider-enforced billing cap. Free-tier requests can still fail on quota, model availability, account verification, or region restrictions.
- Free model quotas are not transferable among provider accounts and must not be bypassed by creating multiple accounts or keys.

## Current YouCash compatibility

The Short Builder supports Gemini, Groq, OpenRouter, and OpenAI text adapters plus a keyless local Ollama adapter at `http://127.0.0.1:11434/api/chat` (override with `YOUCASH_OLLAMA_URL`). For local-only analysis, run a small instruction model such as `qwen2.5:3b` with Ollama; requests keep no API key, use a 4096-token context, zero the app-side spend estimate, and ask Ollama to unload after two minutes idle. It has separate runtime-loaded role instructions in `agents/shorts/`: Moment Scout selects transcript moments and Hook Writer drafts a separate hook. Each role can be configured with its own provider, key, and model, or Hook Writer can reuse Moment Scout's configuration. The role files define prompts; output formats and candidate validation remain constrained in the Rust code.

The service sends transcript text to the configured model. It does not send source video, frames, or secret keys to another agent. Provider calls are sequential and use the selected role's API adapter. The app keeps entered keys in process memory until restart. Environment variables remain supported. The estimate ceiling is app-side logic, not an external provider hard cap; verify actual provider billing and model access.

This is a minimal orchestration pipeline, not a general agent runtime: roles, schemas, permitted inputs, and handoffs are explicit in code. For a no-cost first experiment, choose a currently free model in the provider's dashboard and use a short, non-sensitive transcript. Gemini unpaid-service privacy terms still apply.

## Official sources

- [Gemini API pricing and free-tier availability](https://ai.google.dev/gemini-api/docs/pricing)
- [Gemini API rate limits and active quota dashboard](https://ai.google.dev/gemini-api/docs/rate-limits)
- [Gemini API additional terms, including unpaid-service data use](https://ai.google.dev/gemini-api/docs/terms)
- [GroqCloud rate limits](https://console.groq.com/docs/rate-limits)
- [OpenRouter limits](https://openrouter.ai/docs/api/reference/limits)
- [OpenRouter FAQ and free-model daily request limits](https://openrouter.ai/docs/faq)
- [OpenAI API credits for eligible ChatGPT subscribers](https://developers.openai.com/api/docs/guides/chatgpt-api-credits)
- [OpenAI billing and the separation between ChatGPT and API billing](https://help.openai.com/en/articles/9039756-managing-billing-for-chatgpt-and-the-api-platform)
