pub const LUCIDE: &[u8] = include_bytes!("../../assets/fonts/lucide.ttf");
pub const JETBRAINS_MONO: &[u8] = include_bytes!("../../assets/fonts/JetBrainsMono-Regular.ttf");
pub const ATKINSON_REGULAR: &[u8] =
    include_bytes!("../../assets/fonts/AtkinsonHyperlegibleNext-Regular.ttf");
pub const ATKINSON_MEDIUM: &[u8] =
    include_bytes!("../../assets/fonts/AtkinsonHyperlegibleNext-Medium.ttf");
pub const ATKINSON_SEMIBOLD: &[u8] =
    include_bytes!("../../assets/fonts/AtkinsonHyperlegibleNext-SemiBold.ttf");
pub const NOTO_SANS_REGULAR: &[u8] = include_bytes!("../../assets/fonts/NotoSans-Regular.ttf");
pub const NOTO_SANS_MEDIUM: &[u8] = include_bytes!("../../assets/fonts/NotoSans-Medium.ttf");

pub const ALL: [&[u8]; 7] = [
    LUCIDE,
    JETBRAINS_MONO,
    ATKINSON_REGULAR,
    ATKINSON_MEDIUM,
    ATKINSON_SEMIBOLD,
    NOTO_SANS_REGULAR,
    NOTO_SANS_MEDIUM,
];
