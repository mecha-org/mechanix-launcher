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

    pub fn label(&self, key: &str) -> Option<&str> {
        let (_, label) = self.0.iter().find(|(k, _)| k == key)?;
        Some(label)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &str)> {
        self.0.iter().map(|(k, l)| (k.as_str(), l.as_str()))
    }
}
