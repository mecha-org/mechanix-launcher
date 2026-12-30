use crate::ongoing_dbus::methods::ParseError;

const DONE: u32 = 1;
const FAILED: u32 = 2;
const CANCELLED: u32 = 3;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Done,
    Failed(String),
    Cancelled,
    // The dbus connection between the application and the broker closed
    // This could be due to app crashes or even app restarts
    ClientGone,
}

impl Outcome {
    pub fn parse(outcome: u32, message: String) -> Result<Self, ParseError> {
        match outcome {
            FAILED => Ok(Self::Failed(message)),
            DONE | CANCELLED if !message.is_empty() => Err(ParseError::UnexpectedMessage),
            DONE => Ok(Self::Done),
            CANCELLED => Ok(Self::Cancelled),
            _ => Err(ParseError::UnknownOutcome),
        }
    }

    pub fn label(&self) -> &str {
        match self {
            Self::Done => "Completed",
            Self::Failed(message) if message.is_empty() => "Failed",
            Self::Failed(message) => message,
            Self::Cancelled => "Cancelled",
            Self::ClientGone => "App closed unexpectedly",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_failed_job_takes_a_message() {
        let failed = Outcome::parse(FAILED, "Disk full".into()).ok().unwrap();
        assert_eq!(failed.label(), "Disk full");
        let no_reason = Outcome::parse(FAILED, String::new()).ok().unwrap();
        assert_eq!(no_reason.label(), "Failed");

        assert!(Outcome::parse(DONE, String::new()).is_ok());
        assert!(Outcome::parse(DONE, "Disk full".into()).is_err());
    }

    #[test]
    fn an_unknown_outcome_is_rejected() {
        for outcome in [0, 4] {
            assert!(Outcome::parse(outcome, String::new()).is_err());
        }
    }
}
