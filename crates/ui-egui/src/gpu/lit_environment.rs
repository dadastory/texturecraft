use super::{Arc, Session};

/// The viewport environment a program read its diffuse light from: name, rotation bits and the
/// identity of an imported environment image (a re-imported resource differs)
#[derive(Debug, PartialEq)]
pub(super) struct LitEnvironment {
    pub(super) name: String,
    pub(super) rotation: u32,
    pub(super) image: usize,
}

impl LitEnvironment {
    pub(super) fn of(session: &Session) -> Self {
        let display = &session.doc.project.display;
        Self { name: display.environment.clone(), rotation: display.env_rotation.to_bits(), image: Self::image(session) }
    }

    pub(super) fn image(session: &Session) -> usize {
        let display = &session.doc.project.display;
        display.environment_resource().and_then(|name| session.images.get(name)).map_or(0, |image| Arc::as_ptr(image) as usize)
    }

    pub(super) fn matches(&self, session: &Session) -> bool {
        let display = &session.doc.project.display;
        self.name == display.environment && self.rotation == display.env_rotation.to_bits() && self.image == Self::image(session)
    }
}
