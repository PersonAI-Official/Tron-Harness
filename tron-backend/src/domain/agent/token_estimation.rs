//! Pure in-process heuristic pre-flight token estimation for text, dense JSON
//! tool payloads, image headers, and online provider-usage calibration.

use std::{
    collections::{HashMap, VecDeque},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
};

use base64::Engine;
use serde::Serialize;

use super::{AgentMessage, AgentMessagePart, AgentModelIdentity, AgentModelProtocol};

/// Fixed per-message protocol framing overhead (role and boundary tags, 3~5 tokens).
pub const MESSAGE_FRAMING_TOKENS: usize = 4;

/// Fixed per-tool-call JSON envelope overhead (id/type/function wrapper).
pub const TOOL_CALL_FRAMING_TOKENS: usize = 8;

/// Fallback token estimate for images whose dimensions cannot be read from header
/// (e.g. remote URLs or unknown/corrupt binary headers).
pub const DEFAULT_IMAGE_FALLBACK_TOKENS: usize = 1_500;

/// Minimum width and height in pixels accepted by vision model providers.
pub const MIN_MODEL_IMAGE_DIMENSION_PX: u32 = 10;

/// Claude image token upper bound: `min(4784, ceil(w/28) * ceil(h/28))`.
const CLAUDE_IMAGE_MAX_TOKENS: u128 = 4_784;

/// OpenAI / generic multimodal image token upper bound to prevent 4K/5K/long
/// screenshots from triggering false compaction or budget rejection.
const GENERIC_IMAGE_MAX_TOKENS: u128 = 4_096;

const BASE_FACTOR_BPS: u32 = 10_000;
const MIN_CALIBRATION_FACTOR_BPS: u32 = 5_000;
const MAX_CALIBRATION_FACTOR_BPS: u32 = 20_000;
const MIN_OBSERVABLE_RAW_TOKENS: u128 = 256;
const DIRECT_SEED_MIN_RAW_TOKENS: u128 = 2_000;
const MIN_PLAUSIBLE_OBSERVED_BPS: u128 = 2_500;
const MAX_PLAUSIBLE_OBSERVED_BPS: u128 = 40_000;
const MAX_CALIBRATION_ENTRIES: usize = 512;
const MAX_MODEL_PRIOR_ENTRIES: usize = 128;

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum ImageTokenModelFamily {
    Claude,
    Generic,
}

impl ImageTokenModelFamily {
    pub fn from_model(_protocol: AgentModelProtocol, model_name: &str) -> Self {
        let lower = model_name.to_ascii_lowercase();
        if lower.contains("claude")
            || lower.contains("opus")
            || lower.contains("sonnet")
            || lower.contains("haiku")
        {
            Self::Claude
        } else {
            Self::Generic
        }
    }
}

/// Single-pass Unicode heuristic using exact integer math (x100):
/// `ceil(1.5 * N_CJK + 0.35 * N_ASCII + 2.0 * N_Emoji + 1.0 * N_other)`.
pub fn estimate_text_tokens(text: &str) -> usize {
    estimate_weighted_text(text, 35)
}

/// Dense JSON heuristic for tool schemas, tool call arguments, and tool outputs:
/// ASCII/code/punctuation at `chars / 2.5` (0.40), keeping CJK at 1.5, Emoji at 2.0,
/// and other BMP Unicode at 1.0 so Chinese inside JSON is never underestimated.
pub fn estimate_json_text_tokens(text: &str) -> usize {
    estimate_weighted_text(text, 40)
}

pub fn estimate_json_value_tokens<T: Serialize>(value: &T) -> Result<usize, serde_json::Error> {
    let json = serde_json::to_string(value)?;
    Ok(estimate_json_text_tokens(&json))
}

fn estimate_weighted_text(text: &str, ascii_weight_hundredths: u128) -> usize {
    let mut weighted = 0u128;
    for ch in text.chars() {
        let weight = if ch.is_ascii() {
            ascii_weight_hundredths
        } else if is_cjk_or_fullwidth(ch) {
            150
        } else if is_emoji_scalar(ch) {
            200
        } else {
            100
        };
        weighted = weighted.saturating_add(weight);
    }
    usize::try_from(weighted.div_ceil(100)).unwrap_or(usize::MAX)
}

fn is_cjk_or_fullwidth(ch: char) -> bool {
    matches!(
        ch,
        '\u{3000}'..='\u{303F}'
            | '\u{3040}'..='\u{30FF}'
            | '\u{3400}'..='\u{4DBF}'
            | '\u{4E00}'..='\u{9FFF}'
            | '\u{AC00}'..='\u{D7AF}'
            | '\u{F900}'..='\u{FAFF}'
            | '\u{FE30}'..='\u{FE4F}'
            | '\u{FF00}'..='\u{FFEF}'
    )
}

fn is_emoji_scalar(ch: char) -> bool {
    ch >= '\u{1F000}' || matches!(ch, '\u{2600}'..='\u{27BF}')
}

/// Scales `(width, height)` proportionally so `max(width, height) <= max_edge`.
pub fn fit_dimensions_within(width: u32, height: u32, max_edge: u32) -> (u32, u32) {
    if width == 0 || height == 0 || max_edge == 0 {
        return (width, height);
    }
    let longest = width.max(height);
    if longest <= max_edge {
        return (width, height);
    }
    let scaled_w = (u64::from(width) * u64::from(max_edge)).div_ceil(u64::from(longest)) as u32;
    let scaled_h = (u64::from(height) * u64::from(max_edge)).div_ceil(u64::from(longest)) as u32;
    (scaled_w.max(1), scaled_h.max(1))
}

pub fn estimate_image_tokens_from_dimensions(
    width: u32,
    height: u32,
    family: ImageTokenModelFamily,
) -> usize {
    if width == 0 || height == 0 {
        return DEFAULT_IMAGE_FALLBACK_TOKENS;
    }
    let (width, height) = fit_dimensions_within(width, height, 1568);
    let w = u128::from(width);
    let h = u128::from(height);
    let tokens = match family {
        ImageTokenModelFamily::Claude => w
            .div_ceil(28)
            .saturating_mul(h.div_ceil(28))
            .min(CLAUDE_IMAGE_MAX_TOKENS),
        ImageTokenModelFamily::Generic => w
            .div_ceil(32)
            .saturating_mul(h.div_ceil(32))
            .saturating_mul(12)
            .div_ceil(10)
            .min(GENERIC_IMAGE_MAX_TOKENS),
    };
    usize::try_from(tokens.max(1)).unwrap_or(usize::MAX)
}

pub fn estimate_image_bytes_tokens(bytes: &[u8], family: ImageTokenModelFamily) -> usize {
    parse_image_dimensions_from_bytes(bytes).map_or(DEFAULT_IMAGE_FALLBACK_TOKENS, |(w, h)| {
        estimate_image_tokens_from_dimensions(w, h, family)
    })
}

pub fn estimate_base64_image_tokens(
    mime_type: &str,
    data: &str,
    family: ImageTokenModelFamily,
) -> usize {
    let trimmed = data.trim();
    if trimmed.is_empty() {
        return DEFAULT_IMAGE_FALLBACK_TOKENS;
    }
    let lower_mime = mime_type.trim().to_ascii_lowercase();
    if !lower_mime.is_empty() && !lower_mime.starts_with("image/") {
        return DEFAULT_IMAGE_FALLBACK_TOKENS;
    }
    parse_image_dimensions_from_base64(trimmed).map_or(DEFAULT_IMAGE_FALLBACK_TOKENS, |(w, h)| {
        estimate_image_tokens_from_dimensions(w, h, family)
    })
}

pub fn parse_image_dimensions_from_base64(raw: &str) -> Option<(u32, u32)> {
    let trimmed = raw.trim();
    let payload = if let Some(rest) = trimmed.strip_prefix("data:") {
        let (_, encoded) = rest.split_once(",")?;
        encoded.trim()
    } else {
        trimmed
    };
    if payload.is_empty() {
        return None;
    }
    // Fast path: PNG / GIF / WebP / BMP headers all fit inside the first 36 bytes.
    let head = decode_base64_prefix(payload, 36)?;
    if head.len() >= 2 && head[0] == 0xFF && head[1] == 0xD8 {
        // JPEG SOF marker may follow EXIF/ICC APP segments.
        let chunk = decode_base64_prefix(payload, 65_536)?;
        if let Some(dims) = parse_image_dimensions_from_bytes(&chunk) {
            return Some(dims);
        }
        if chunk.len() >= 65_535 {
            let larger = decode_base64_prefix(payload, 524_288)?;
            return parse_image_dimensions_from_bytes(&larger);
        }
        return None;
    }
    parse_image_dimensions_from_bytes(&head)
}

/// Validates whether an image input can safely be sent to a multimodal model.
/// Rejects empty, malformed, unsupported-MIME, non-image, or undersized (< 10x10px) payloads
/// before they reach upstream APIs or poison persistent session history.
pub fn validate_model_image_input(mime_type: &str, data: &str) -> Result<(), String> {
    let trimmed = data.trim();
    if trimmed.is_empty() {
        return Err("image payload is empty".into());
    }
    let lower_mime = mime_type.trim().to_ascii_lowercase();
    let (inline_mime, payload) = if let Some(rest) = trimmed.strip_prefix("data:") {
        let Some((meta, encoded)) = rest.split_once(',') else {
            return Err("image data URL is malformed".into());
        };
        let header_mime = meta
            .split(';')
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        (Some(header_mime), encoded.trim())
    } else {
        (None, trimmed)
    };
    let effective_mime = if !lower_mime.is_empty() {
        lower_mime.as_str()
    } else {
        inline_mime.as_deref().unwrap_or("")
    };
    if !effective_mime.is_empty() && !effective_mime.starts_with("image/") {
        return Err(format!(
            "unsupported media MIME type '{effective_mime}' for image input"
        ));
    }
    if trimmed.starts_with("http://")
        || trimmed.starts_with("https://")
        || trimmed.starts_with("local-media:")
        || trimmed.starts_with("artifact:")
    {
        return Ok(());
    }
    if !effective_mime.is_empty()
        && !matches!(
            effective_mime,
            "image/png" | "image/jpeg" | "image/jpg" | "image/webp" | "image/gif"
        )
    {
        return Err(format!(
            "unsupported image MIME type '{effective_mime}' (only PNG/JPEG/WebP/GIF are supported)"
        ));
    }
    if payload.is_empty() {
        return Err("image base64 payload is empty".into());
    }
    let Some(head) = decode_base64_prefix(payload, 36) else {
        return Err("image payload is not valid base64".into());
    };
    let is_png = head.len() >= 24 && head.starts_with(b"\x89PNG\r\n\x1a\n");
    let is_gif = head.len() >= 10 && (head.starts_with(b"GIF87a") || head.starts_with(b"GIF89a"));
    let is_webp = head.len() >= 30 && head.starts_with(b"RIFF") && &head[8..12] == b"WEBP";
    let is_jpeg = head.len() >= 3 && head[0] == 0xFF && head[1] == 0xD8 && head[2] == 0xFF;
    if !is_png && !is_gif && !is_webp && !is_jpeg {
        return Err(
            "image header is corrupt or unsupported (only PNG/JPEG/WebP/GIF are supported)".into(),
        );
    }
    if let Some((width, height)) = parse_image_dimensions_from_base64(trimmed) {
        if width < MIN_MODEL_IMAGE_DIMENSION_PX || height < MIN_MODEL_IMAGE_DIMENSION_PX {
            return Err(format!(
                "image dimensions {width}x{height}px are below minimum {MIN_MODEL_IMAGE_DIMENSION_PX}x{MIN_MODEL_IMAGE_DIMENSION_PX}px"
            ));
        }
        return Ok(());
    }
    if is_jpeg && decode_base64_prefix(payload, 524_288).is_some_and(|bytes| bytes.len() >= 524_288)
    {
        return Ok(());
    }
    Err("image dimensions could not be decoded from payload".into())
}

fn decode_base64_prefix(payload: &str, max_decoded_bytes: usize) -> Option<Vec<u8>> {
    let max_b64_chars = max_decoded_bytes.div_ceil(3).saturating_mul(4);
    let mut clean = Vec::with_capacity(payload.len().min(max_b64_chars));
    let mut truncated = false;
    for byte in payload.bytes() {
        if byte.is_ascii_whitespace() {
            continue;
        }
        if clean.len() >= max_b64_chars {
            truncated = true;
            break;
        }
        clean.push(byte);
    }
    if clean.is_empty() {
        return None;
    }
    if truncated {
        let aligned = (clean.len() / 4) * 4;
        if aligned == 0 {
            return None;
        }
        clean.truncate(aligned);
        return base64::engine::general_purpose::STANDARD_NO_PAD
            .decode(&clean)
            .or_else(|_| base64::engine::general_purpose::STANDARD.decode(&clean))
            .ok();
    }
    base64::engine::general_purpose::STANDARD
        .decode(&clean)
        .or_else(|_| {
            let stripped = clean
                .strip_suffix(b"==")
                .or_else(|| clean.strip_suffix(b"="))
                .unwrap_or(&clean);
            base64::engine::general_purpose::STANDARD_NO_PAD.decode(stripped)
        })
        .ok()
}

pub fn parse_image_dimensions_from_bytes(bytes: &[u8]) -> Option<(u32, u32)> {
    // PNG: 8-byte signature + IHDR chunk (width at 16..20, height at 20..24).
    if bytes.len() >= 24 && bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        let width = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
        let height = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
        return (width > 0 && height > 0).then_some((width, height));
    }
    // GIF87a / GIF89a: width at 6..8, height at 8..10 (LE u16).
    if bytes.len() >= 10 && (bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a")) {
        let width = u32::from(u16::from_le_bytes([bytes[6], bytes[7]]));
        let height = u32::from(u16::from_le_bytes([bytes[8], bytes[9]]));
        return (width > 0 && height > 0).then_some((width, height));
    }
    // WebP: RIFF....WEBP followed by VP8X / VP8L / VP8 chunk.
    if bytes.len() >= 30 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP" {
        match &bytes[12..16] {
            b"VP8X" => {
                let width = 1
                    + (u32::from(bytes[24])
                        | (u32::from(bytes[25]) << 8)
                        | (u32::from(bytes[26]) << 16));
                let height = 1
                    + (u32::from(bytes[27])
                        | (u32::from(bytes[28]) << 8)
                        | (u32::from(bytes[29]) << 16));
                return (width > 0 && height > 0).then_some((width, height));
            }
            b"VP8L" if bytes[20] == 0x2F => {
                let bits = u32::from_le_bytes([bytes[21], bytes[22], bytes[23], bytes[24]]);
                let width = (bits & 0x3FFF) + 1;
                let height = ((bits >> 14) & 0x3FFF) + 1;
                return (width > 0 && height > 0).then_some((width, height));
            }
            b"VP8 " if bytes[23..26] == [0x9D, 0x01, 0x2A] => {
                let width = u32::from(u16::from_le_bytes([bytes[26], bytes[27]]) & 0x3FFF);
                let height = u32::from(u16::from_le_bytes([bytes[28], bytes[29]]) & 0x3FFF);
                return (width > 0 && height > 0).then_some((width, height));
            }
            _ => return None,
        }
    }
    // BMP: BM + DIB header width at 18..22, height at 22..26 (LE i32).
    if bytes.len() >= 26 && bytes.starts_with(b"BM") {
        let width = i32::from_le_bytes([bytes[18], bytes[19], bytes[20], bytes[21]]).unsigned_abs();
        let height =
            i32::from_le_bytes([bytes[22], bytes[23], bytes[24], bytes[25]]).unsigned_abs();
        return (width > 0 && height > 0).then_some((width, height));
    }
    // JPEG: SOI (FF D8), walk markers until SOF.
    if bytes.len() >= 4 && bytes[0] == 0xFF && bytes[1] == 0xD8 {
        let mut idx = 2usize;
        while idx < bytes.len() {
            while idx < bytes.len() && bytes[idx] != 0xFF {
                idx += 1;
            }
            while idx < bytes.len() && bytes[idx] == 0xFF {
                idx += 1;
            }
            if idx >= bytes.len() {
                break;
            }
            let marker = bytes[idx];
            idx += 1;
            if marker == 0xD9 || marker == 0xDA {
                break;
            }
            if marker == 0x00 || marker == 0x01 || (0xD0..=0xD8).contains(&marker) {
                continue;
            }
            if idx + 2 > bytes.len() {
                break;
            }
            let seg_len = usize::from(u16::from_be_bytes([bytes[idx], bytes[idx + 1]]));
            if seg_len < 2 || idx + seg_len > bytes.len() {
                break;
            }
            if matches!(
                marker,
                0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF
            ) && seg_len >= 7
            {
                let height = u32::from(u16::from_be_bytes([bytes[idx + 3], bytes[idx + 4]]));
                let width = u32::from(u16::from_be_bytes([bytes[idx + 5], bytes[idx + 6]]));
                if width > 0 && height > 0 {
                    return Some((width, height));
                }
            }
            idx += seg_len;
        }
    }
    None
}

/// Heuristic token estimate for a domain `AgentMessage`, pricing text, JSON
/// tool payloads, and image headers without serializing Base64 blobs as text.
pub fn estimate_agent_message_tokens(
    message: &AgentMessage,
    family: ImageTokenModelFamily,
) -> usize {
    let mut tokens = MESSAGE_FRAMING_TOKENS;
    for part in &message.parts {
        match part {
            AgentMessagePart::Text { text } => {
                tokens = tokens.saturating_add(estimate_text_tokens(text));
            }
            AgentMessagePart::Image { mime_type, data } => {
                tokens =
                    tokens.saturating_add(estimate_base64_image_tokens(mime_type, data, family));
            }
            AgentMessagePart::ToolCall {
                call_id,
                tool_name,
                input,
                ..
            } => {
                tokens = tokens
                    .saturating_add(TOOL_CALL_FRAMING_TOKENS)
                    .saturating_add(call_id.as_deref().map_or(0, estimate_text_tokens))
                    .saturating_add(estimate_text_tokens(tool_name))
                    .saturating_add(estimate_json_value_tokens(input).unwrap_or(0));
            }
            AgentMessagePart::ToolResult {
                call_id, output, ..
            } => {
                tokens = tokens
                    .saturating_add(call_id.as_deref().map_or(0, estimate_text_tokens))
                    .saturating_add(estimate_json_text_tokens(output));
            }
            AgentMessagePart::Context { text, .. } => {
                tokens = tokens.saturating_add(estimate_text_tokens(text));
            }
            AgentMessagePart::CompactionCheckpoint {
                summary, recent, ..
            } => {
                tokens = tokens
                    .saturating_add(estimate_text_tokens(summary))
                    .saturating_add(estimate_text_tokens(recent));
            }
            AgentMessagePart::Reasoning { .. } | AgentMessagePart::ReasoningSummary { .. } => {}
        }
    }
    tokens
}

/// Online per-(session, model) calibration factor updated from actual provider
/// `usage.input_tokens` using clamped EMA so subsequent turns converge quickly.
pub struct TokenCalibration {
    /// High 32 bits: sample count; low 32 bits: multiplier in bps (10_000 = 1.00x).
    state: AtomicU64,
    /// Optional process-wide model prior updated alongside session observations so
    /// new sessions using the same model start close to reality on turn 1.
    prior: Option<Arc<TokenCalibration>>,
}

impl Default for TokenCalibration {
    fn default() -> Self {
        Self::new()
    }
}

impl TokenCalibration {
    pub fn new() -> Self {
        Self {
            state: AtomicU64::new(pack_calibration_state(0, BASE_FACTOR_BPS)),
            prior: None,
        }
    }

    fn with_prior(prior: Arc<TokenCalibration>) -> Self {
        let initial_factor = prior.factor_bps();
        Self {
            state: AtomicU64::new(pack_calibration_state(0, initial_factor)),
            prior: Some(prior),
        }
    }

    pub fn factor_bps(&self) -> u32 {
        unpack_calibration_state(self.state.load(Ordering::Acquire)).1
    }

    pub fn apply(&self, raw_tokens: usize) -> usize {
        if raw_tokens == 0 {
            return 0;
        }
        let factor = u128::from(self.factor_bps());
        let scaled = (raw_tokens as u128)
            .saturating_mul(factor)
            .div_ceil(u128::from(BASE_FACTOR_BPS));
        usize::try_from(scaled.max(1)).unwrap_or(usize::MAX)
    }

    /// Observe one completed main-model request and smoothly update the factor.
    /// `calibrated_estimate` is the estimate produced under `applied_factor_bps`;
    /// recovering the raw heuristic estimate first prevents feedback oscillation.
    pub fn observe(
        &self,
        calibrated_estimate: usize,
        applied_factor_bps: u32,
        actual_input_tokens: usize,
    ) {
        if calibrated_estimate == 0 || applied_factor_bps == 0 || actual_input_tokens == 0 {
            return;
        }
        let raw = ((calibrated_estimate as u128) * u128::from(BASE_FACTOR_BPS))
            / u128::from(applied_factor_bps);
        if raw < MIN_OBSERVABLE_RAW_TOKENS {
            return;
        }
        let observed_bps = ((actual_input_tokens as u128) * u128::from(BASE_FACTOR_BPS)) / raw;
        if !(MIN_PLAUSIBLE_OBSERVED_BPS..=MAX_PLAUSIBLE_OBSERVED_BPS).contains(&observed_bps) {
            return;
        }
        let clamped = observed_bps.clamp(
            u128::from(MIN_CALIBRATION_FACTOR_BPS),
            u128::from(MAX_CALIBRATION_FACTOR_BPS),
        ) as u32;
        self.apply_observation(clamped, raw >= DIRECT_SEED_MIN_RAW_TOKENS);
        if let Some(prior) = &self.prior {
            prior.apply_observation(clamped, raw >= DIRECT_SEED_MIN_RAW_TOKENS);
        }
    }

    fn apply_observation(&self, clamped: u32, large_sample: bool) {
        let mut current = self.state.load(Ordering::Acquire);
        loop {
            let (samples, old_factor) = unpack_calibration_state(current);
            let next_factor = if samples == 0 && large_sample {
                u64::from(clamped)
            } else if samples == 0 {
                (u64::from(old_factor) * 3 + u64::from(clamped) * 7) / 10
            } else {
                (u64::from(old_factor) * 6 + u64::from(clamped) * 4) / 10
            }
            .clamp(
                u64::from(MIN_CALIBRATION_FACTOR_BPS),
                u64::from(MAX_CALIBRATION_FACTOR_BPS),
            ) as u32;
            let next = pack_calibration_state(samples.saturating_add(1), next_factor);
            match self.state.compare_exchange_weak(
                current,
                next,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => break,
                Err(actual) => current = actual,
            }
        }
    }
}

fn pack_calibration_state(samples: u32, factor_bps: u32) -> u64 {
    (u64::from(samples) << 32) | u64::from(factor_bps)
}

fn unpack_calibration_state(packed: u64) -> (u32, u32) {
    ((packed >> 32) as u32, packed as u32)
}

/// Bounded in-memory calibration cache scoped by `(session_scope, model_identity)`,
/// backed by per-model priors so new sessions inherit recent model efficiency.
#[derive(Default)]
pub struct TokenCalibrationStore {
    inner: Mutex<CalibrationCache>,
}

#[derive(Default)]
struct CalibrationCache {
    entries: HashMap<(String, AgentModelIdentity), Arc<TokenCalibration>>,
    order: VecDeque<(String, AgentModelIdentity)>,
    model_priors: HashMap<AgentModelIdentity, Arc<TokenCalibration>>,
    model_prior_order: VecDeque<AgentModelIdentity>,
}

impl TokenCalibrationStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn get_or_create(
        &self,
        session_scope: &str,
        identity: AgentModelIdentity,
    ) -> Arc<TokenCalibration> {
        let key = (session_scope.to_owned(), identity.clone());
        let Ok(mut guard) = self.inner.lock() else {
            return Arc::new(TokenCalibration::new());
        };
        if let Some(existing) = guard.entries.get(&key) {
            return Arc::clone(existing);
        }
        let prior = if let Some(existing) = guard.model_priors.get(&identity) {
            Arc::clone(existing)
        } else {
            while guard.model_priors.len() >= MAX_MODEL_PRIOR_ENTRIES {
                let Some(oldest) = guard.model_prior_order.pop_front() else {
                    break;
                };
                guard.model_priors.remove(&oldest);
            }
            let created = Arc::new(TokenCalibration::new());
            guard
                .model_priors
                .insert(identity.clone(), Arc::clone(&created));
            guard.model_prior_order.push_back(identity);
            created
        };
        while guard.entries.len() >= MAX_CALIBRATION_ENTRIES {
            let Some(oldest) = guard.order.pop_front() else {
                break;
            };
            guard.entries.remove(&oldest);
        }
        let calibration = Arc::new(TokenCalibration::with_prior(prior));
        guard.entries.insert(key.clone(), Arc::clone(&calibration));
        guard.order.push_back(key);
        calibration
    }
}
