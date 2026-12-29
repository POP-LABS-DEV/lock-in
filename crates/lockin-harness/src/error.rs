#[derive(Debug, Clone, thiserror::Error)]
pub enum HarnessError {
    #[error("{0}")]
    Preflight(String),
    #[error("{0}")]
    Check(String),
    #[error("{0}")]
    Run(String),
}

impl HarnessError {
    #[must_use]
    pub const fn is_preflight(&self) -> bool {
        matches!(self, Self::Preflight(_))
    }

    #[must_use]
    pub const fn exit_code(&self) -> i32 {
        match self {
            Self::Preflight(_) => 2,
            Self::Check(_) | Self::Run(_) => 1,
        }
    }
}
