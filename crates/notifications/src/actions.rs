pub const DEFAULT: &str = "default";

/// The key of the button that opens a field to reply in.
pub const INLINE_REPLY: &str = "inline-reply";

#[derive(Default, Debug, Clone)]
pub struct NotificationActions(Vec<(String, String)>);

impl NotificationActions {
    pub fn parse(actions: Vec<String>) -> Self {
        let pairs = actions
            .chunks_exact(2)
            .map(|pair| (pair[0].clone(), pair[1].clone()))
            .collect();
        Self(pairs)
    }

    /// `(key, label)` pairs, as they are shown.
    pub fn from_pairs(pairs: Vec<(String, String)>) -> Self {
        Self(pairs)
    }

    pub fn label(&self, key: &str) -> Option<&str> {
        let (_, label) = self.0.iter().find(|(k, _)| k == key)?;
        Some(label)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &str)> {
        self.0.iter().map(|(k, l)| (k.as_str(), l.as_str()))
    }

    /// Whether a tap on the card has an action to invoke.
    pub fn has_default(&self) -> bool {
        self.0.iter().any(|(k, _)| k == DEFAULT)
    }

    /// The actions shown as buttons: all but [`DEFAULT`].
    pub fn buttons(&self) -> impl Iterator<Item = (&str, &str)> {
        self.iter().filter(|(k, _)| *k != DEFAULT)
    }
}
