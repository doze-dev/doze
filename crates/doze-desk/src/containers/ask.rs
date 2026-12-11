//! What the app asks of the engine on a person's behalf: one word for each, so a Needs you fix, a palette row, a
//! menu entry and a page's button all name the same thing, and the hub does it in one place.

/// One thing asked of the engine. Its word is what a fix's `verb` and a palette row's `verb` carry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ask {
    /// `container.start`: wake a sleeping container, or start a stopped one.
    Start,
    /// `container.sleep`: put an awake container to sleep now; a connection wakes it.
    Sleep,
    /// `container.stop`.
    Stop,
    /// `container.remove`.
    Remove,
    /// `engine.wake`.
    WakeEngine,
    /// `engine.stop`: sleep the engine (forced once the person said yes to stopping its containers).
    SleepEngine,
    /// `disk.reclaim`: remove the images nothing uses.
    Clean,
    /// `volume.remove`: a volume's data goes, once its name was typed.
    RemoveVolume,
}

impl Ask {
    /// Every ask.
    pub const ALL: [Ask; 8] = [
        Ask::Start,
        Ask::Sleep,
        Ask::Stop,
        Ask::Remove,
        Ask::WakeEngine,
        Ask::SleepEngine,
        Ask::Clean,
        Ask::RemoveVolume,
    ];

    /// Its word.
    #[must_use]
    pub const fn word(self) -> &'static str {
        match self {
            Ask::Start => "start",
            Ask::Sleep => "sleep-container",
            Ask::Stop => "stop",
            Ask::Remove => "remove",
            Ask::WakeEngine => "wake-engine",
            Ask::SleepEngine => "sleep-engine",
            Ask::Clean => "clean",
            Ask::RemoveVolume => "remove-volume",
        }
    }

    /// The ask a word names.
    #[must_use]
    pub fn of(word: &str) -> Option<Ask> {
        Ask::ALL.into_iter().find(|a| a.word() == word)
    }

    /// What it is to a doze stack's container, whose sleep and wake its stack's daemon does
    /// (`doze_containers_view::stack`): Sleep is the stack's sleep, Start its wake; the rest are the engine's.
    #[must_use]
    pub const fn stack_verb(self) -> Option<doze_containers_view::stack::StackVerb> {
        use doze_containers_view::stack::StackVerb;
        match self {
            Ask::Sleep => Some(StackVerb::Sleep),
            Ask::Start => Some(StackVerb::Wake),
            _ => None,
        }
    }
}

/// The key that stands for the Containers tab where a stack's key stands for a stack: in a Needs you item's
/// place, a palette row's doing.
pub const KEY: &str = "containers";
