pub(crate) const LUCIDE: &[u8] = include_bytes!("../../assets/fonts/lucide.ttf");
pub(crate) const JETBRAINS_MONO: &[u8] =
    include_bytes!("../../assets/fonts/JetBrainsMono-Regular.ttf");
pub(crate) const ATKINSON_REGULAR: &[u8] =
    include_bytes!("../../assets/fonts/AtkinsonHyperlegibleNext-Regular.ttf");
pub(crate) const ATKINSON_MEDIUM: &[u8] =
    include_bytes!("../../assets/fonts/AtkinsonHyperlegibleNext-Medium.ttf");
pub(crate) const ATKINSON_SEMIBOLD: &[u8] =
    include_bytes!("../../assets/fonts/AtkinsonHyperlegibleNext-SemiBold.ttf");
pub(crate) const NOTO_SANS_REGULAR: &[u8] =
    include_bytes!("../../assets/fonts/NotoSans-Regular.ttf");
pub(crate) const NOTO_SANS_MEDIUM: &[u8] = include_bytes!("../../assets/fonts/NotoSans-Medium.ttf");

pub(crate) const ALL: [&[u8]; 7] = [
    LUCIDE,
    JETBRAINS_MONO,
    ATKINSON_REGULAR,
    ATKINSON_MEDIUM,
    ATKINSON_SEMIBOLD,
    NOTO_SANS_REGULAR,
    NOTO_SANS_MEDIUM,
];
