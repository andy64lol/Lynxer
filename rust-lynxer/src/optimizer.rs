use crate::ast::Program;

#[derive(Debug, Clone, Default)]
pub struct Stats {
    pub constant_folds: usize,
    pub dead_branches: usize,
    pub short_circuits: usize,
}

/// Minimal optimizer pass. Currently a safe no-op placeholder wired into the
/// execution path; full literal-fold/branch-pruning should be ported from the
/// C++ optimizer while preserving semantics.
pub fn optimize_program(_program: &mut Program) -> Stats {
    Stats::default()
}
