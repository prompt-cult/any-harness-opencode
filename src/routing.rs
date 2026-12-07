/// Model family classification for upstream routing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ModelFamily {
    /// OpenAI Responses passthrough: gpt-*, o1*, o3*, grok-*, muse-*,
    /// subq-*, tinsel-*
    Gpt,
    /// Anthropic /messages translation: claude-*, minimax-*, qwen*
    Claude,
    /// OpenAI-compatible /chat/completions translation:
    /// glm-*, kimi-*, deepseek-*, longcat-*, mimo-*, hy-*, beam-*,
    /// mistral-*, iceman-*, flint-*, nemotron-*, seaglass-*, step-5
    Chat,
    Unknown,
}

use crate::ProxyKind;

/// Classify a model name into a family for routing decisions.
///
/// The prefix rules mirror the live `/inference` catalogs (verified
/// 2026-12-07): the OpenCode Models (Zen) lane serves `minimax-m3` and
/// `qwen3.8-max` via Chat Completions while the Go lane serves them via
/// Anthropic Messages, so those two models route by lane. Gpt is checked
/// first so that broad prefixes can never swallow a gpt/o-family model.
pub(crate) fn classify_model(model: &str, kind: ProxyKind) -> ModelFamily {
    if model.starts_with("gpt-")
        || model.starts_with("o1")
        || model.starts_with("o3")
        || model.starts_with("grok-")
        || model.starts_with("muse-")
        || model.starts_with("subq-")
        || model.starts_with("tinsel-")
    {
        return ModelFamily::Gpt;
    }

    if model.starts_with("claude-") || model.starts_with("minimax-") || model.starts_with("qwen") {
        // Chat Completions exceptions inside otherwise-Anthropic families:
        // MiniMax m3.1/m4 serve Chat Completions on both lanes, and the
        // OpenCode Models (Zen) lane also serves minimax-m3 and qwen3.8-max
        // via Chat Completions.
        let chat_by_lane = kind == ProxyKind::OpencodeZen
            && (model.starts_with("minimax-m3") || model.starts_with("qwen3.8-max"));
        let chat_family = model.starts_with("minimax-m3.1-") || model.starts_with("minimax-m4");
        if chat_by_lane || chat_family {
            return ModelFamily::Chat;
        }
        return ModelFamily::Claude;
    }

    if model.starts_with("glm-")
        || model.starts_with("kimi-")
        || model.starts_with("deepseek-")
        || model.starts_with("longcat-")
        || model.starts_with("mimo-")
        || model.starts_with("hy-")
        || model.starts_with("beam-")
        || model.starts_with("mistral-")
        || model.starts_with("iceman-")
        || model.starts_with("flint-")
        || model.starts_with("nemotron-")
        || model.starts_with("seaglass-")
        || model.starts_with("big-pickle")
        || model.starts_with("step-5")
    {
        return ModelFamily::Chat;
    }

    ModelFamily::Unknown
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;

    use crate::ProxyKind;

    const ZEN: ProxyKind = ProxyKind::OpencodeZen;
    const GO: ProxyKind = ProxyKind::OpencodeGo;

    #[test]
    fn test_classify_gpt() {
        assert_eq!(classify_model("gpt-4o", ZEN), ModelFamily::Gpt);
        assert_eq!(classify_model("gpt-5.4", GO), ModelFamily::Gpt);
        assert_eq!(classify_model("gpt-5.4-mini", ZEN), ModelFamily::Gpt);
        assert_eq!(classify_model("o1-preview", ZEN), ModelFamily::Gpt);
        assert_eq!(classify_model("o3-mini", GO), ModelFamily::Gpt);
        assert_eq!(classify_model("grok-4", ZEN), ModelFamily::Gpt);
        assert_eq!(classify_model("muse-large", ZEN), ModelFamily::Gpt);
        assert_eq!(
            classify_model("subq-savant-1.4-free", ZEN),
            ModelFamily::Gpt
        );
        assert_eq!(classify_model("subq-savant-1.4-free", GO), ModelFamily::Gpt);
        assert_eq!(classify_model("tinsel-alpha-free", ZEN), ModelFamily::Gpt);
    }

    #[test]
    fn test_classify_claude() {
        assert_eq!(
            classify_model("claude-sonnet-4-20250514", ZEN),
            ModelFamily::Claude
        );
        assert_eq!(classify_model("claude-haiku-4-5", GO), ModelFamily::Claude);
        assert_eq!(
            classify_model("claude-3.5-sonnet", ZEN),
            ModelFamily::Claude
        );
        assert_eq!(classify_model("qwen3.5-plus", ZEN), ModelFamily::Claude);
        assert_eq!(classify_model("qwen3.6-plus", ZEN), ModelFamily::Claude);
        assert_eq!(classify_model("qwen3.7-plus", GO), ModelFamily::Claude);
        assert_eq!(classify_model("qwen3.8-flash", ZEN), ModelFamily::Claude);
        assert_eq!(classify_model("qwen3.8-flash", GO), ModelFamily::Claude);
        assert_eq!(classify_model("qwen4-max", GO), ModelFamily::Claude);
        assert_eq!(classify_model("qwen-coder", ZEN), ModelFamily::Claude);
        // The Go lane serves minimax-m3 and qwen3.8-max via Messages.
        assert_eq!(classify_model("minimax-m3", GO), ModelFamily::Claude);
        assert_eq!(classify_model("qwen3.8-max", GO), ModelFamily::Claude);
    }

    #[test]
    fn test_classify_chat() {
        assert_eq!(classify_model("glm-5.3-flash", ZEN), ModelFamily::Chat);
        assert_eq!(classify_model("kimi-k2", ZEN), ModelFamily::Chat);
        assert_eq!(classify_model("deepseek-v4-flash", GO), ModelFamily::Chat);
        assert_eq!(classify_model("longcat-flash", ZEN), ModelFamily::Chat);
        assert_eq!(classify_model("mimo-7b", GO), ModelFamily::Chat);
        assert_eq!(classify_model("hy-unify", ZEN), ModelFamily::Chat);
        assert_eq!(classify_model("beam-contributor", GO), ModelFamily::Chat);
        assert_eq!(classify_model("mistral-large-4", ZEN), ModelFamily::Chat);
        assert_eq!(classify_model("iceman-free", ZEN), ModelFamily::Chat);
        assert_eq!(
            classify_model("iceman-contributor-free", GO),
            ModelFamily::Chat
        );
        assert_eq!(classify_model("flint-40b-free", ZEN), ModelFamily::Chat);
        assert_eq!(
            classify_model("nemotron-3.5-lightning-free", ZEN),
            ModelFamily::Chat
        );
        assert_eq!(
            classify_model("seaglass-alpha-free", ZEN),
            ModelFamily::Chat
        );
        assert_eq!(classify_model("minimax-m3.1-flash", GO), ModelFamily::Chat);
        assert_eq!(classify_model("minimax-m4", GO), ModelFamily::Chat);
    }

    #[test]
    fn zen_serves_minimax_m3_and_qwen3_8_max_via_chat() {
        // Live catalogs: the OpenCode Models lane lists both as Chat
        // Completions models (verified 2026-12-07).
        assert_eq!(classify_model("minimax-m3", ZEN), ModelFamily::Chat);
        assert_eq!(classify_model("qwen3.8-max", ZEN), ModelFamily::Chat);
    }

    #[test]
    fn step5_routes_to_chat_on_both_lanes() {
        // Step 5 (StepFun) is carried by the Go provider/model list and is a
        // Chat Completions model; it is never invoked in development.
        assert_eq!(classify_model("step-5", ZEN), ModelFamily::Chat);
        assert_eq!(classify_model("step-5", GO), ModelFamily::Chat);
    }

    #[test]
    fn test_classify_unknown() {
        assert_eq!(classify_model("gemini-pro", ZEN), ModelFamily::Unknown);
        assert_eq!(classify_model("llama-3", GO), ModelFamily::Unknown);
        assert_eq!(classify_model("", ZEN), ModelFamily::Unknown);
    }

    #[test]
    fn gpt_is_checked_before_chat_prefixes() {
        assert_eq!(classify_model("gpt-hybrid", ZEN), ModelFamily::Gpt);
        assert_eq!(classify_model("o3-hy", ZEN), ModelFamily::Gpt);
        assert_eq!(classify_model("mimo-gpt-5", ZEN), ModelFamily::Chat);
    }
}
