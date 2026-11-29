#![deny(clippy::float_arithmetic)]

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// MEMNET protocol — contextual routing for distributed ternary matrices & adaptive streams.
/// Replaces static IP addressing with intent-based resolution (`ayeos_memnet_protocol.md`).
/// Zero floating-point arithmetic (`FP_OPS = 0`): scores and adjustments use Q10 (`1024 = 1.0`).
pub const MEMNET_UNIT_Q10: i32 = 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemnetAddress {
    pub geo: Option<String>,
    pub role: String,
    pub tags: Vec<String>,
    pub vector_hash: Option<String>,
}

impl MemnetAddress {
    /// Parses a canonical `geo:... + role:... + tags:a,b,c + vector:...` context address string.
    pub fn parse(expr: &str) -> Self {
        let mut geo = None;
        let mut role = String::new();
        let mut tags = Vec::new();
        let mut vector_hash = None;

        for part in expr.split('+').map(str::trim).filter(|s| !s.is_empty()) {
            if let Some(g) = part.strip_prefix("geo:") {
                geo = Some(g.trim().to_string());
            } else if let Some(r) = part.strip_prefix("role:") {
                role = r.trim().to_string();
            } else if let Some(ts) = part.strip_prefix("tags:") {
                for t in ts.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                    tags.push(t.to_string());
                }
            } else if let Some(t) = part.strip_prefix("tag:") {
                for sub in t.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                    tags.push(sub.to_string());
                }
            } else if let Some(v) = part.strip_prefix("vector:") {
                vector_hash = Some(v.trim().to_string());
            }
        }

        Self {
            geo,
            role,
            tags,
            vector_hash,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MemnetNode {
    pub address: MemnetAddress,
    pub host: String,
    pub port: u16,
    pub alive: bool,
}

/// A MEMNET capsule — an .m8 knowledge capsule containing a ternary matrix (`relevance_q10` in Q10).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MemnetCapsule {
    pub capsule_id: String,
    pub address: MemnetAddress,
    pub payload_type: String,
    pub payload_b64: String,
    pub relevance_q10: u32,
    pub timestamp: u64,
}

/// Pipe capacity metrics influencing MEMNET adaptive delivery (`loss_bps` = parts per 10,000).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PipeCapacity {
    pub bandwidth_kbps: u32,
    pub jitter_ms: u16,
    pub loss_bps: u16,
}

impl PipeCapacity {
    pub const fn abundant() -> Self {
        Self {
            bandwidth_kbps: 50_000,
            jitter_ms: 4,
            loss_bps: 10, // 0.1%
        }
    }

    pub const fn constrained() -> Self {
        Self {
            bandwidth_kbps: 1_200,
            jitter_ms: 45,
            loss_bps: 400, // 4%
        }
    }

    pub const fn severe() -> Self {
        Self {
            bandwidth_kbps: 64,
            jitter_ms: 180,
            loss_bps: 1_500, // 15%
        }
    }

    /// Exact integer pipe health score in `0..=1024` (Q10).
    pub fn health_score_q10(&self) -> u32 {
        let bw_q10 = (((self.bandwidth_kbps as u64) * 1024) / 10_000).min(1024);
        // jitter penalty: 0.5 * min(jitter / 250, 0.5) => min(jitter * 1024 / 250, 512) / 2
        let jitter_pen_q10 = (((self.jitter_ms as u64) * 1024) / 250).min(512) / 2;
        // loss penalty: min(loss_bps * 2 * 1024 / 10000, 614)
        let loss_pen_q10 = (((self.loss_bps as u64) * 2048) / 10_000).min(614);
        let j_factor = 1024 - jitter_pen_q10;
        let l_factor = 1024 - loss_pen_q10;
        let prod = (bw_q10 * j_factor * l_factor) >> 20;
        prod.min(1024) as u32
    }
}

/// Origin of dynamic interest feedback (`ayeos_memnet_protocol.md`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FeedbackSource {
    HumanInteraction,
    AiInference,
    MissionObjective,
}

/// Mid-stream priority vote from an end node (`importance_adjust_q10` in `-1024..=1024`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PriorityFeedback {
    pub stream_id: String,
    pub channel: String,
    pub tile_id: Option<String>,
    pub importance_adjust_q10: i32,
    pub source: FeedbackSource,
}

/// End-node interest profile for Adaptive Relevance-Aware Streaming.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct InterestProfile {
    pub node_address: MemnetAddress,
    pub prioritized_channels: Vec<String>,
    pub deprioritized_channels: Vec<String>,
    pub adjustments_q10: BTreeMap<String, i32>,
}

impl InterestProfile {
    pub fn super_bowl_default() -> Self {
        Self {
            node_address: MemnetAddress::parse(
                "geo:missouri + role:subscriber.super_bowl + tags:ball,key_players,commentary + vector:SB2025-MAIN",
            ),
            prioritized_channels: vec!["video.main".into(), "audio.commentary".into()],
            deprioritized_channels: vec!["video.alt_angle".into(), "audio.crowd_noise".into()],
            adjustments_q10: BTreeMap::new(),
        }
    }

    pub fn apply_feedback(&mut self, fb: &PriorityFeedback) {
        let key = match &fb.tile_id {
            Some(tile) => format!("{}#{}", fb.channel, tile),
            None => fb.channel.clone(),
        };
        let entry = self.adjustments_q10.entry(key).or_insert(0);
        *entry = (*entry + fb.importance_adjust_q10).clamp(-1024, 1024);

        if *entry >= 154 {
            // >= 0.15 in Q10 (154/1024)
            self.deprioritized_channels
                .retain(|c| !c.eq_ignore_ascii_case(&fb.channel));
            if !self
                .prioritized_channels
                .iter()
                .any(|c| c.eq_ignore_ascii_case(&fb.channel))
            {
                self.prioritized_channels.push(fb.channel.clone());
            }
        }
    }
}

/// A multi-modal stream chunk routed over MEMNET (`importance_q10` in `0..=1024`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StreamChunk {
    pub stream_id: String,
    pub channel: String,
    pub tile_id: Option<String>,
    pub importance_q10: i32,
    pub refinement_layer: u8,
    pub address: MemnetAddress,
    pub summary_fallback: Option<String>,
}

/// Delivery action decided by a MEMNET router for a `StreamChunk`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum StreamDelivery {
    DeliverEnhanced {
        effective_importance_q10: i32,
        context_augmentation: String,
    },
    DeliverFull {
        effective_importance_q10: i32,
    },
    ContextDecayDropLayer {
        effective_importance_q10: i32,
        dropped_layer: u8,
    },
    CollapseToSummary {
        effective_importance_q10: i32,
        summary_capsule: String,
    },
    PrunedByInterest {
        effective_importance_q10: i32,
        channel: String,
    },
}

/// Evaluates how a `StreamChunk` should be shaped/delivered given `PipeCapacity` and `InterestProfile`
/// using exact Q10 integer arithmetic (`1024 = 1/1`).
pub fn evaluate_stream_delivery(
    chunk: &StreamChunk,
    profile: &InterestProfile,
    pipe: &PipeCapacity,
) -> StreamDelivery {
    let mut eff = chunk.importance_q10;
    if let Some(&adj) = profile.adjustments_q10.get(&chunk.channel) {
        eff += adj;
    }
    if let Some(ref tile) = chunk.tile_id {
        let key = format!("{}#{}", chunk.channel, tile);
        if let Some(&adj) = profile.adjustments_q10.get(&key) {
            eff += adj;
        }
    }

    let is_deprioritized = profile
        .deprioritized_channels
        .iter()
        .any(|c| c.eq_ignore_ascii_case(&chunk.channel));
    let is_prioritized = profile
        .prioritized_channels
        .iter()
        .any(|c| c.eq_ignore_ascii_case(&chunk.channel));

    if is_prioritized {
        eff += 154; // +0.15 * 1024
    }
    if is_deprioritized {
        eff -= 461; // -0.45 * 1024
    }
    eff = eff.clamp(0, 1024);

    // Prune deprioritized streams even if bandwidth is plentiful (eff < 0.65 -> 666)
    if is_deprioritized && eff < 666 {
        return StreamDelivery::PrunedByInterest {
            effective_importance_q10: eff,
            channel: chunk.channel.clone(),
        };
    }

    let health = pipe.health_score_q10();
    // health < 0.15 (154)
    if health < 154 && chunk.channel.starts_with("video.") {
        return StreamDelivery::CollapseToSummary {
            effective_importance_q10: eff,
            summary_capsule: chunk
                .summary_fallback
                .clone()
                .unwrap_or_else(|| format!("summary:{}", chunk.stream_id)),
        };
    }

    // health < 0.55 (563), eff < 0.90 (922)
    if health < 563 && chunk.refinement_layer > 0 && eff < 922 {
        return StreamDelivery::ContextDecayDropLayer {
            effective_importance_q10: eff,
            dropped_layer: chunk.refinement_layer,
        };
    }

    // eff >= 0.85 (870)
    if eff >= 870 {
        return StreamDelivery::DeliverEnhanced {
            effective_importance_q10: eff,
            context_augmentation: format!(
                "m8:enhanced(stream={},tags={})",
                chunk.stream_id,
                chunk.address.tags.join(",")
            ),
        };
    }

    StreamDelivery::DeliverFull {
        effective_importance_q10: eff,
    }
}

/// The LINOSV genesis node — the root of the ayeOS ternary mesh.
pub fn genesis_node(host: &str, port: u16) -> MemnetNode {
    MemnetNode {
        address: MemnetAddress {
            geo: None,
            role: "matrix.ternary.genesis".into(),
            tags: vec!["linosv".into(), "genesis".into(), "ayeos".into()],
            vector_hash: Some("LINOSV-GENESIS-0".into()),
        },
        host: host.into(),
        port,
        alive: true,
    }
}

/// Score a capsule's relevance to a node's declared interests in exact Q10 (`1024 = 1.0`, min `102`).
pub fn relevance_score_q10(capsule: &MemnetCapsule, node: &MemnetNode) -> u32 {
    let mut score: u32 = 0;
    if let (Some(cg), Some(ng)) = (&capsule.address.geo, &node.address.geo) {
        if cg.eq_ignore_ascii_case(ng) {
            score += 1_536; // 1.5 * 1024
        }
    }
    for tag in &capsule.address.tags {
        if node.address.tags.contains(tag) {
            score += 1_024;
        }
    }
    if capsule.address.role == node.address.role {
        score += 2_048;
    }
    if let (Some(cv), Some(nv)) = (&capsule.address.vector_hash, &node.address.vector_hash) {
        let prefix_len = cv
            .chars()
            .zip(nv.chars())
            .take_while(|(a, b)| a == b)
            .count() as u32;
        score += prefix_len * 512;
    }
    score.max(102)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contextual_address_parsing_and_relevance() {
        let addr = MemnetAddress::parse(
            "geo:cvn78 + role:aircraft.f18.ground_ai + tags:radar_diagnostics,bctl_v3,cold_start + vector:LINOSV-GENESIS-1",
        );
        assert_eq!(addr.geo.as_deref(), Some("cvn78"));
        assert_eq!(addr.role, "aircraft.f18.ground_ai");
        assert_eq!(addr.tags, vec!["radar_diagnostics", "bctl_v3", "cold_start"]);
        assert_eq!(addr.vector_hash.as_deref(), Some("LINOSV-GENESIS-1"));
    }

    #[test]
    fn adaptive_relevance_streaming_super_bowl() {
        let mut profile = InterestProfile::super_bowl_default();
        let addr = profile.node_address.clone();

        let main_video = StreamChunk {
            stream_id: "sb_2025_final".into(),
            channel: "video.main".into(),
            tile_id: Some("x08y04".into()),
            importance_q10: 922, // ~0.90
            refinement_layer: 1,
            address: addr.clone(),
            summary_fallback: Some("Bray just scored".into()),
        };
        let alt_cam = StreamChunk {
            stream_id: "sb_2025_final".into(),
            channel: "video.alt_angle".into(),
            tile_id: Some("x12y08".into()),
            importance_q10: 563, // ~0.55
            refinement_layer: 1,
            address: addr,
            summary_fallback: None,
        };

        assert!(matches!(
            evaluate_stream_delivery(&main_video, &profile, &PipeCapacity::abundant()),
            StreamDelivery::DeliverEnhanced { .. }
        ));
        assert!(matches!(
            evaluate_stream_delivery(&alt_cam, &profile, &PipeCapacity::abundant()),
            StreamDelivery::PrunedByInterest { .. }
        ));

        profile.apply_feedback(&PriorityFeedback {
            stream_id: "sb_2025_final".into(),
            channel: "video.alt_angle".into(),
            tile_id: Some("x12y08".into()),
            importance_adjust_q10: 358, // ~0.35
            source: FeedbackSource::AiInference,
        });
        assert!(matches!(
            evaluate_stream_delivery(&alt_cam, &profile, &PipeCapacity::abundant()),
            StreamDelivery::DeliverEnhanced { .. }
        ));

        assert_eq!(
            evaluate_stream_delivery(&main_video, &profile, &PipeCapacity::severe()),
            StreamDelivery::CollapseToSummary {
                effective_importance_q10: 1024,
                summary_capsule: "Bray just scored".into(),
            }
        );
    }
}
