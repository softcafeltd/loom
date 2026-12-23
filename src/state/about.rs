#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompanyLink {
    Website,
    Email,
}

impl CompanyLink {
    pub const fn address(self) -> &'static str {
        match self {
            Self::Website => "softcafesolution.com",
            Self::Email => "info@softcafesolution.com",
        }
    }

    pub const fn target(self) -> &'static str {
        match self {
            Self::Website => "https://softcafesolution.com/",
            Self::Email => "mailto:info@softcafesolution.com",
        }
    }
}

#[derive(Debug, Default)]
pub struct AboutPanel {
    pub licences_shown: bool,
    pub unopened_link: Option<CompanyLink>,
}
