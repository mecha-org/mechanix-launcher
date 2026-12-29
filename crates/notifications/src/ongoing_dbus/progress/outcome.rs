#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Unknown,
    Done,
    Failed,
    Cancelled,
    // The dbus connection between the application and the broker closed
    // This could be due to app crashes or even app restarts
    ClientGone,
}

impl From<u32> for Outcome {
    fn from(outcome: u32) -> Self {
        match outcome {
            1 => Self::Done,
            2 => Self::Failed,
            3 => Self::Cancelled,
            _ => Self::Unknown,
        }
    }
}

impl Outcome {
    pub fn label(self) -> &'static str {
        match self {
            Self::Unknown => "Finished",
            Self::Done => "Completed",
            Self::Failed => "Failed",
            Self::Cancelled => "Cancelled",
            Self::ClientGone => "App closed unexpectedly",
        }
    }
}
