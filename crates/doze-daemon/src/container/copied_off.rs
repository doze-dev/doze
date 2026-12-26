//! Where the containers engine's client does not build (Windows): no container has data here.

use super::ContainerPlanner;
use doze_control::DataView;

impl ContainerPlanner {
    pub(crate) fn data(&self) -> DataView {
        DataView {
            name: self.want.block.clone(),
            kind: "container".into(),
            image: self.want.image.clone(),
            container: self.want.container.clone(),
            refused: "containers do not run on this system yet".into(),
            ..DataView::default()
        }
    }

    pub(crate) fn hold(&self) {
        self.held.store(true, std::sync::atomic::Ordering::SeqCst);
    }

    pub(crate) fn let_go(&self) {
        self.held.store(false, std::sync::atomic::Ordering::SeqCst);
    }
}
