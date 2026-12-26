use super::super::{Result, Scene};

const MAX_NAMED: usize = 20;

pub(super) enum Failure {
    File(String),
    Object(String),
}

impl From<String> for Failure {
    fn from(reason: String) -> Self {
        Self::Object(reason)
    }
}

impl From<&str> for Failure {
    fn from(reason: &str) -> Self {
        Self::Object(reason.into())
    }
}

#[derive(Default)]
pub(super) struct LeftOut {
    count: usize,
    named: Vec<String>,
}

impl LeftOut {
    pub fn add(&mut self, name: Option<String>, reason: &str) {
        self.count += 1;
        if self.named.len() < MAX_NAMED {
            let subject = name.map_or_else(
                || "An object with an unreadable name".into(),
                |name| format!("\"{name}\""),
            );
            self.named
                .push(format!("{subject} was left out: {reason}."));
        }
    }

    pub fn report(self, scene: &mut Scene) -> Result<()> {
        if let (false, Some(first)) = (scene.has_geometry(), self.named.first()) {
            return Err(format!("no mesh object could be shown. {first}"));
        }
        let unnamed = self.count - self.named.len();
        for message in self.named {
            scene.warn(message);
        }
        if unnamed > 0 {
            scene.warn(if unnamed == 1 {
                "And 1 more object was left out.".into()
            } else {
                format!("And {unnamed} more objects were left out.")
            });
        }
        Ok(())
    }
}
