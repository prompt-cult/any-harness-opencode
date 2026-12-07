//! Translate the inference API's raw `/models` response into the OAI
//! Responses `ModelsResponse` shape (`{"models":[ModelInfo,…]}`) that the
//! Vibe client deserializes.
//!
//! Only chat-capable models are surfaced; embeddings, moderation, OCR, and
//! other non-chat models are filtered out. The inference lists use the
//! models.dev shape (`type: "chat"` etc., `limit.context`); legacy entries
//! with a `capabilities.completion_chat` object or neither field are still
//! tolerated.

use anyhow::Context;
use anyhow::Result;
use serde::Deserialize;

use crate::models::ConfigShellToolType;
use crate::models::ModelInfo;
use crate::models::ModelVisibility;
use crate::models::ModelsResponse;
use crate::models::ReasoningSummary;
use crate::models::TruncationPolicyConfig;
use crate::models::WebSearchToolType;
use crate::models::default_input_modalities;

/// Fallback context window used when Chat omits `max_context_length`.
const DEFAULT_CONTEXT_WINDOW: i64 = 128_000;
/// Byte budget for input truncation; overridable per-model via config.
const DEFAULT_TRUNCATION_BYTES: i64 = 10_000;

/// Top-level Chat `/models` envelope. Extra fields are ignored.
#[derive(Debug, Deserialize)]
struct ChatModelList {
    #[serde(default)]
    data: Vec<ChatModel>,
}

/// A single model entry. Only the fields we map are declared; all are
/// tolerant of omission so upstream schema drift does not hard-fail discovery.
///
/// The official inference lists carry a typed `type` field (`"chat"`,
/// `"embedding"`, `"decision"`, …) and a `limit.context` window; some legacy
/// fixtures carry a `capabilities.completion_chat` object instead, and
/// entries with neither field are treated as chat-capable.
#[derive(Debug, Deserialize)]
struct ChatModel {
    id: String,
    #[serde(default)]
    r#type: Option<String>,
    #[serde(default)]
    capabilities: Option<ChatCapabilities>,
    #[serde(default)]
    max_context_length: Option<i64>,
    #[serde(default)]
    limit: Option<ChatLimit>,
}

#[derive(Debug, Default, Deserialize)]
struct ChatCapabilities {
    /// `None` when the entry carries a `capabilities` object without the
    /// legacy `completion_chat` flag (the official live shape) — the `type`
    /// field then decides.
    #[serde(default)]
    completion_chat: Option<bool>,
}

#[derive(Debug, Default, Deserialize)]
struct ChatLimit {
    #[serde(default)]
    context: Option<i64>,
}

/// Whether an upstream entry is chat-capable.
fn is_chat_capable(model: &ChatModel) -> bool {
    // A legacy `capabilities.completion_chat` flag wins when present.
    if let Some(Some(chat)) = model.capabilities.as_ref().map(|c| c.completion_chat) {
        return chat;
    }
    // Otherwise the official typed `type` field decides; entries with
    // neither field are treated as chat-capable.
    match model.r#type.as_deref() {
        Some(kind) => kind == "chat",
        None => true,
    }
}

/// Result of translating a Chat `/models` payload.
#[derive(Debug)]
pub struct TranslatedModels {
    /// The `ModelsResponse` to serve the client.
    pub response: ModelsResponse,
    /// Chat-capable models seen upstream before glob exclusions, so the proxy
    /// can log `loaded N models, M after exclusions`.
    pub chat_loaded: usize,
}

/// Per-model metadata override applied during translation.
#[derive(Debug, Default, Clone)]
pub struct ModelTranslateOverride {
    /// Replacement system instructions for the discovered model.
    pub base_instructions: Option<String>,
}

/// Parse raw Chat `/models` JSON and build a [`ModelsResponse`].
///
/// Models whose ID matches any glob in `exclude` are dropped before
/// priorities are assigned, so the surviving list is densely ordered.
/// `overrides` is keyed by upstream model ID.
pub fn translate_chat_models(
    raw: &[u8],
    exclude: &globset::GlobSet,
    overrides: &std::collections::HashMap<String, ModelTranslateOverride>,
) -> Result<TranslatedModels> {
    let list: ChatModelList =
        serde_json::from_slice(raw).context("parsing Chat /models response")?;

    let chat_capable: Vec<ChatModel> = list.data.into_iter().filter(is_chat_capable).collect();
    let chat_loaded = chat_capable.len();

    let models = chat_capable
        .into_iter()
        .filter(|m| !exclude.is_match(&m.id))
        .enumerate()
        .map(|(index, m)| {
            let ovr = overrides.get(&m.id).cloned().unwrap_or_default();
            model_info_for(index, m, ovr)
        })
        .collect();

    Ok(TranslatedModels {
        response: ModelsResponse { models },
        chat_loaded,
    })
}

/// Build a fully-populated [`ModelInfo`] for a chat-capable Chat model.
///
/// `ModelInfo` has no `Default`, so every field is set explicitly. Optional and
/// reasoning-related metadata Chat does not provide is left empty/`None`;
/// users can override context window and related limits via config.
/// Base instructions are served for every discovered model unless a
/// `model_overrides` entry replaces them for a specific model. Includes an
/// identity line so models answer "what model are you?" with the selected
/// model ID instead of an upstream alias name.
const DEFAULT_BASE_INSTRUCTIONS: &str = include_str!("../prompt.md");

fn model_info_for(index: usize, m: ChatModel, ovr: ModelTranslateOverride) -> ModelInfo {
    // Official lists report the context window under `limit.context`; legacy
    // entries keep `max_context_length`.
    let context_window = m
        .limit
        .as_ref()
        .and_then(|limit| limit.context)
        .or(m.max_context_length)
        .unwrap_or(DEFAULT_CONTEXT_WINDOW);
    ModelInfo {
        slug: m.id.clone(),
        display_name: m.id,
        description: None,
        default_reasoning_level: None,
        supported_reasoning_levels: Vec::new(),
        shell_type: ConfigShellToolType::ShellCommand,
        visibility: ModelVisibility::List,
        supported_in_api: true,
        priority: index as i32,
        additional_speed_tiers: Vec::new(),
        availability_nux: None,
        upgrade: None,
        base_instructions: ovr
            .base_instructions
            .unwrap_or_else(|| DEFAULT_BASE_INSTRUCTIONS.to_string()),
        model_messages: None,
        supports_reasoning_summaries: false,
        default_reasoning_summary: ReasoningSummary::Auto,
        support_verbosity: false,
        default_verbosity: None,
        apply_patch_tool_type: None,
        web_search_tool_type: WebSearchToolType::Text,
        truncation_policy: TruncationPolicyConfig::bytes(DEFAULT_TRUNCATION_BYTES),
        supports_parallel_tool_calls: true,
        supports_image_detail_original: false,
        context_window: Some(context_window),
        auto_compact_token_limit: None,
        effective_context_window_percent: 95,
        experimental_supported_tools: Vec::new(),
        input_modalities: default_input_modalities(),
        used_fallback_model_metadata: false,
        supports_search_tool: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use globset::Glob;
    use globset::GlobSetBuilder;
    use pretty_assertions::assert_eq;

    const FIXTURE: &str = include_str!("../tests/fixtures/chat_models.json");

    fn no_exclusions() -> globset::GlobSet {
        GlobSetBuilder::new().build().expect("empty globset")
    }

    fn no_overrides() -> std::collections::HashMap<String, ModelTranslateOverride> {
        std::collections::HashMap::new()
    }

    fn globset_of(patterns: &[&str]) -> globset::GlobSet {
        let mut builder = GlobSetBuilder::new();
        for pattern in patterns {
            builder.add(Glob::new(pattern).expect("valid glob"));
        }
        builder.build().expect("globset")
    }

    #[test]
    fn filters_to_chat_capable_models() {
        let out = translate_chat_models(FIXTURE.as_bytes(), &no_exclusions(), &no_overrides())
            .expect("translate");
        // Fixture: zai-glm-5-2 and chat-medium-latest are chat; chat-embed is not.
        assert_eq!(out.response.models.len(), 2);
        assert_eq!(out.chat_loaded, 2);
        assert!(out.response.models.iter().all(|m| m.slug != "chat-embed"));
    }

    #[test]
    fn exclusion_globs_drop_matching_models() {
        let exclude = globset_of(&["zai-glm-5-2", "*-medium-*"]);
        let out = translate_chat_models(FIXTURE.as_bytes(), &exclude, &no_overrides())
            .expect("translate");
        assert!(out.response.models.is_empty());
        assert_eq!(out.chat_loaded, 2);
    }

    #[test]
    fn exact_exclusion_keeps_prefixed_variant() {
        let exclude = globset_of(&["glm-5-2"]);
        let raw = br#"{"object":"list","data":[
            {"id":"glm-5-2","capabilities":{"completion_chat":true}},
            {"id":"zai-glm-5-2","capabilities":{"completion_chat":true}}
        ]}"#;
        let out = translate_chat_models(raw, &exclude, &no_overrides()).expect("translate");
        assert_eq!(out.response.models.len(), 1);
        assert_eq!(out.response.models[0].slug, "zai-glm-5-2");
        // Priorities are dense after filtering.
        assert_eq!(out.response.models[0].priority, 0);
    }

    #[test]
    fn mvp_model_has_expected_fields() {
        let out = translate_chat_models(FIXTURE.as_bytes(), &no_exclusions(), &no_overrides())
            .expect("translate");
        let glm = out
            .response
            .models
            .iter()
            .find(|m| m.slug == "zai-glm-5-2")
            .expect("glm present");
        assert_eq!(glm.display_name, "zai-glm-5-2");
        assert_eq!(glm.visibility, ModelVisibility::List);
        assert_eq!(glm.shell_type, ConfigShellToolType::ShellCommand);
        assert!(glm.supported_in_api);
        assert_eq!(glm.context_window, Some(131_072));
    }

    #[test]
    fn defaults_context_window_when_missing() {
        let out = translate_chat_models(FIXTURE.as_bytes(), &no_exclusions(), &no_overrides())
            .expect("translate");
        let medium = out
            .response
            .models
            .iter()
            .find(|m| m.slug == "chat-medium-latest")
            .expect("medium present");
        assert_eq!(medium.context_window, Some(DEFAULT_CONTEXT_WINDOW));
    }

    #[test]
    fn output_round_trips_through_models_response_deserializer() {
        let out = translate_chat_models(FIXTURE.as_bytes(), &no_exclusions(), &no_overrides())
            .expect("translate");
        let json = serde_json::to_vec(&out.response).expect("serialize");
        let reparsed: ModelsResponse = serde_json::from_slice(&json).expect("deserialize");
        assert_eq!(reparsed, out.response);
    }

    #[test]
    fn default_instructions_come_from_prompt_md() {
        let out = translate_chat_models(FIXTURE.as_bytes(), &no_exclusions(), &no_overrides())
            .expect("translate");
        let glm = out
            .response
            .models
            .iter()
            .find(|m| m.slug == "zai-glm-5-2")
            .expect("glm present");
        assert!(glm.base_instructions.contains("Prompt Cult"));
        assert!(glm.base_instructions.contains("Model identity"));
    }

    #[test]
    fn override_replaces_base_instructions_for_one_model() {
        let mut overrides = std::collections::HashMap::new();
        overrides.insert(
            "zai-glm-5-2".to_string(),
            ModelTranslateOverride {
                base_instructions: Some("You are zai-glm-5-2, period.".to_string()),
            },
        );
        let out = translate_chat_models(FIXTURE.as_bytes(), &no_exclusions(), &overrides)
            .expect("translate");
        let glm = out
            .response
            .models
            .iter()
            .find(|m| m.slug == "zai-glm-5-2")
            .expect("glm present");
        assert_eq!(glm.base_instructions, "You are zai-glm-5-2, period.");
        let medium = out
            .response
            .models
            .iter()
            .find(|m| m.slug == "chat-medium-latest")
            .expect("medium present");
        assert!(medium.base_instructions.contains("Prompt Cult"));
    }

    #[test]
    fn empty_data_yields_empty_models() {
        let out = translate_chat_models(
            br#"{"object":"list","data":[]}"#,
            &no_exclusions(),
            &no_overrides(),
        )
        .expect("translate");
        assert!(out.response.models.is_empty());
        assert_eq!(out.chat_loaded, 0);
    }

    #[test]
    fn opencode_plain_entries_without_capabilities_are_chat_capable() {
        let out = translate_chat_models(
            br#"{"object":"list","data":[
                {"id":"glm-5.3-flash","object":"model","created":1,"owned_by":"opencode"},
                {"id":"claude-haiku-4-5","object":"model","created":1,"owned_by":"opencode"}
            ]}"#,
            &no_exclusions(),
            &no_overrides(),
        )
        .expect("translate");
        assert_eq!(out.chat_loaded, 2);
        assert_eq!(out.response.models.len(), 2);
        let ids: Vec<&str> = out
            .response
            .models
            .iter()
            .map(|m| m.slug.as_str())
            .collect();
        assert_eq!(ids, ["glm-5.3-flash", "claude-haiku-4-5"]);
    }

    #[test]
    fn live_shape_types_filter_non_chat_entries() {
        // The official inference lists use models.dev `type` fields; only
        // "chat" entries surface. step-5 is carried (Go lane).
        let raw = br#"{"object":"list","data":[
            {"id":"glm-5.3-flash","type":"chat"},
            {"id":"step-5","type":"chat"},
            {"id":"bge-m3","type":"embedding"},
            {"id":"jev-1.14","type":"decision"},
            {"id":"gemini-nano-banana-2.1","type":"image"},
            {"id":"gpt-live-1","type":"realtime"}
        ]}"#;
        let out = translate_chat_models(raw, &no_exclusions(), &no_overrides()).expect("translate");
        assert_eq!(out.chat_loaded, 2);
        assert_eq!(out.response.models.len(), 2);
        let ids: Vec<&str> = out
            .response
            .models
            .iter()
            .map(|m| m.slug.as_str())
            .collect();
        assert_eq!(ids, ["glm-5.3-flash", "step-5"]);
    }

    #[test]
    fn capabilities_object_without_completion_chat_falls_back_to_type() {
        // The official live shape carries a capabilities object with no
        // completion_chat flag; the type field decides.
        let raw = br#"{"object":"list","data":[
            {"id":"glm-5.3-flash","type":"chat","capabilities":{"tools":{"supported":true}}},
            {"id":"bge-m3","type":"embedding","capabilities":{"foo":1}}
        ]}"#;
        let out = translate_chat_models(raw, &no_exclusions(), &no_overrides()).expect("translate");
        assert_eq!(out.chat_loaded, 1);
        assert_eq!(out.response.models[0].slug, "glm-5.3-flash");
    }

    #[test]
    fn limit_context_maps_to_context_window() {
        let raw = br#"{"object":"list","data":[
            {"id":"glm-5.3-flash","type":"chat","limit":{"context":1000000,"output":131072}}
        ]}"#;
        let out = translate_chat_models(raw, &no_exclusions(), &no_overrides()).expect("translate");
        assert_eq!(out.response.models[0].context_window, Some(1_000_000));
    }

    #[test]
    fn legacy_max_context_length_still_wins_when_limit_absent() {
        let raw = br#"{"object":"list","data":[
            {"id":"glm-5.3-flash","capabilities":{"completion_chat":true},"max_context_length":131072}
        ]}"#;
        let out = translate_chat_models(raw, &no_exclusions(), &no_overrides()).expect("translate");
        assert_eq!(out.response.models[0].context_window, Some(131_072));
    }
}
