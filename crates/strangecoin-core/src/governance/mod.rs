pub mod scip;

pub use scip::{
    activation_height_for, current_consensus_rules, current_consensus_version, evaluate_window,
    passes_threshold, registry_from_headers, window_bounds, window_index_for, ActivationRecord,
    ActivationRegistry, ConsensusRules, GovernanceError, Height, ScipDocument, ScipId, ScipStatus,
    WindowTally, DEFAULT_ACTIVATION_DELAY, SCIP_MAX_ID, SCIP_SUPPORT_DEN, SCIP_SUPPORT_NUM,
    SCIP_WINDOW_BLOCKS,
};
