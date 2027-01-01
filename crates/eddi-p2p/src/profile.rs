/// Network profile selected by the application.
///
/// Corporate and unknown networks are the default. Home mode is used only
/// when the application selects it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Profile {
    #[default]
    Corporate,
    Home,
}

impl Profile {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Corporate => "corporate",
            Self::Home => "home",
        }
    }
}

/// Optional Tor use on the home profile.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TorMode {
    #[default]
    Off,
    Client,
    Host,
}

impl TorMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Client => "client",
            Self::Host => "host",
        }
    }

    pub fn enabled(self) -> bool {
        !matches!(self, Self::Off)
    }

    pub fn hosts(self) -> bool {
        matches!(self, Self::Host)
    }
}

/// Meeting path used to introduce peers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MeetPath {
    #[default]
    Relay,
    Onion,
}

impl MeetPath {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Relay => "relay",
            Self::Onion => "onion",
        }
    }
}
