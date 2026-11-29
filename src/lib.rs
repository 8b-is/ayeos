#![deny(clippy::float_arithmetic)]
#![allow(
    clippy::chunks_exact_to_as_chunks,
    clippy::collapsible_match,
    clippy::manual_is_multiple_of,
    clippy::manual_pattern_char_comparison,
    clippy::precedence,
    clippy::too_many_arguments,
    clippy::useless_borrows_in_formatting
)]

pub mod boot_mt6768;
pub mod desktop;
pub mod genesis;
pub mod gov_defense;
pub mod memnet;
pub mod memnet_fabric;
pub mod mt6631;
pub mod oxicast;
pub mod phoenix_audio;
pub mod phx_sentinel;
pub mod pool;
pub mod prng;
pub mod quant;
pub mod uefi_bootloader;

pub use genesis::{
    cap_mask, default_master_key_path, derive_learning_genesis, encode_memnet_frame,
    encode_memnet_frame_v2, generate_csprng_key_32, load_or_create_master_key,
    load_or_create_master_key_at, verify_memnet_frame, verify_memnet_frame_monotonic,
    CapabilityTicket, SovereignProfileVault, ENTROPY_TRACK, ENTROPY_URI, LEARNING_AXIOM,
    MEMNET_HEADER_LEN, MEMNET_V2_HEADER_LEN,
};

pub use gov_defense::{
    build_gov_defense_assurance_report, CommercialTier, GovDefenseAssuranceReport,
    SovereignControlStatus,
};

pub use memnet::{
    evaluate_stream_delivery, genesis_node, relevance_score_q10, FeedbackSource, InterestProfile,
    MemnetAddress, MemnetCapsule, MemnetNode, PipeCapacity, PriorityFeedback, StreamChunk,
    StreamDelivery,
};
pub use mt6631::{
    arm_mt6631_rf_and_afe, catmull_rom_upsample_16x, poll_mt6631_v540, rds_checkword,
    rds_encode_block, rds_verify_block, AfeFmRoute, ConnsysGate, ConnsysMode, ConnsysStage,
    FmTuner, HqaCmd, HqaFrame, Mt6631Controller, RdsDecoder, WavePool64x36, WmtPatchManifest,
    WMT_MCU_READY_MAGIC,
};
pub use pool::{
    decode_inbound_voice_frame, encode_outbound_voice_frame, linear16_to_ulaw, step_pool_fdtd_i32,
    synthesize_pool_harmonic_chime, ulaw_to_linear16, InboundPoolVoiceFrame,
};
pub use prng::{rne_shr16_i128, seed_hash, seed_hash_hex, Xoshiro128, LINOSV_SEED};
pub use quant::{
    dequantize, dequantize_q16, genesis, quantize, quantize_q16, ternary_matmul, ternary_matvec,
    ternary_matvec_auto, ternary_matvec_metal, RationalPq, TernaryMatrix,
};
