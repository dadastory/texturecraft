use super::{DisplaySettings, ENVIRONMENT_WORDS, EnvironmentSh};

/// A program's late-bound environment words: where they start in the side table, the display
/// settings of the compiled project (environment and rotation) and, once the images are known,
/// the words.
#[derive(Debug)]
pub(super) struct LateEnvironment {
    pub(super) word: u32,
    pub(super) display: DisplaySettings,
    pub(super) words: Option<[u32; ENVIRONMENT_WORDS]>,
}

impl LateEnvironment {
    pub(super) fn new(word: Option<u32>, display: &DisplaySettings) -> Option<Self> {
        word.map(|word| Self { word, display: display.clone(), words: None })
    }

    pub(super) fn set(&mut self, environment: &EnvironmentSh) {
        let mut words = [0; ENVIRONMENT_WORDS];
        for (word, value) in words.iter_mut().zip(environment.coefficients().iter().flatten().chain([environment.rotation()].iter())) {
            *word = value.to_bits();
        }
        self.words = Some(words);
    }
}
