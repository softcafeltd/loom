#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum JobKind {
    Request,
    Parse,
    Format,
    Token,
    Describe,
    Schema,
}

impl JobKind {
    pub(crate) const COUNT: usize = 6;

    pub(crate) const fn index(self) -> usize {
        match self {
            JobKind::Request => 0,
            JobKind::Parse => 1,
            JobKind::Format => 2,
            JobKind::Token => 3,
            JobKind::Describe => 4,
            JobKind::Schema => 5,
        }
    }
}
