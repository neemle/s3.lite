use crate::internal::event::{EventTarget, TargetID};

/// An event target that is active, not active or cannot say.
pub(super) struct Notifier {
    pub(super) id: &'static str,
    pub(super) active: Option<bool>,
}

impl EventTarget for Notifier {
    fn id(&self) -> TargetID {
        TargetID { id: self.id.to_string(), name: "webhook".to_string() }
    }

    fn is_active(&self) -> anyhow::Result<bool> {
        self.active.ok_or_else(|| anyhow::anyhow!("unreachable"))
    }

    fn save(&self, _event: crate::internal::event::Event) -> anyhow::Result<()> {
        Ok(())
    }

    fn send_from_store(&self, _key: crate::internal::store::Key) -> anyhow::Result<()> {
        Ok(())
    }

    fn close(&self) -> anyhow::Result<()> {
        Ok(())
    }

    fn store(&self) -> Option<&dyn crate::internal::store::Store<crate::internal::event::Event>> {
        None
    }
}
