//! Vector icons on a 24-unit grid, and [`IconCache`] which rasterizes each (icon, size) once.
//!
//! Each glyph uses a two-unit stroke and clipped corners. Glyphs are rasterized into
//! coverage masks, so one cached mask serves every colour and drawing an icon is a single masked blend.
//!
//! ```
//! use yarixos_ui::{Icon, IconCache};
//! use yarixos_gfx::{Color, Point, Surface};
//! let mut cache = IconCache::new();
//! let mut s = Surface::new(32, 32);
//! cache.draw(&mut s.canvas(), Icon::Folder, Point::new(8, 8), 16, Color::BLACK);
//! assert!(cache.len() == 1);
//! ```

use alloc::vec::Vec;

use yarixos_gfx::{Canvas, Color, Mask, Path, Point, Rasterizer, Rect, Surface, Transform};

/// A built-in icon.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[allow(missing_docs)]
pub enum Icon {
    Folder,
    File,
    FileText,
    Image,
    Terminal,
    Settings,
    Search,
    Close,
    Minimize,
    Maximize,
    ChevronLeft,
    ChevronRight,
    ChevronUp,
    ChevronDown,
    ArrowLeft,
    ArrowRight,
    ArrowUp,
    ArrowDown,
    Plus,
    Minus,
    Check,
    Trash,
    Home,
    Refresh,
    Play,
    Pause,
    Info,
    Warning,
    Cpu,
    Memory,
    Clock,
    Power,
    Wifi,
    Volume,
    VolumeMute,
    Grid,
    Menu,
    More,
    Edit,
    Copy,
    Star,
    Sun,
    Moon,
    Download,
    Upload,
    Lock,
    User,
    Eye,
    Calculator,
    Note,
    Network,
    Yarix,
    Counter,
    Agent,
    Navigator,
    Browser,
    Monitor,
    Drive,
    Eject,
}

impl Icon {
    /// Identity colour for an app glyph on the current desktop palette.
    pub fn app_accent(self, dark: bool) -> Color {
        let (light, night) = match self {
            Self::Eye => (0x85561D, 0xE9CA83),
            Self::Clock => (0x006F74, 0x67DEE4),
            Self::Grid => (0x633DB2, 0xAE91FF),
            Self::Counter => (0x966000, 0xFFD34F),
            Self::Terminal => (0x267336, 0x76EC87),
            Self::Agent => (0x98257B, 0xFA8BE0),
            Self::Folder => (0x995000, 0xFFAC53),
            Self::Edit => (0x2259A5, 0x79ACFF),
            Self::Calculator => (0x607208, 0xC9E858),
            Self::Drive => (0x584A91, 0xCABDFF),
            Self::Monitor => (0xAC3440, 0xFF8189),
            Self::Settings => (0x425D70, 0xB8CFDF),
            Self::Navigator => (0x007454, 0x53E1AF),
            Self::Browser => (0x006E9C, 0x60D2FF),
            Self::Search => (0x963E14, 0xFFA47D),
            _ => return if dark { crate::ACCENT_DARK } else { crate::ACCENT_LIGHT },
        };
        Color::hex(if dark { night } else { light })
    }

    /// Every icon, in declaration order.
    pub const ALL: &'static [Icon] = &[
        Icon::Folder,
        Icon::File,
        Icon::FileText,
        Icon::Image,
        Icon::Terminal,
        Icon::Settings,
        Icon::Search,
        Icon::Close,
        Icon::Minimize,
        Icon::Maximize,
        Icon::ChevronLeft,
        Icon::ChevronRight,
        Icon::ChevronUp,
        Icon::ChevronDown,
        Icon::ArrowLeft,
        Icon::ArrowRight,
        Icon::ArrowUp,
        Icon::ArrowDown,
        Icon::Plus,
        Icon::Minus,
        Icon::Check,
        Icon::Trash,
        Icon::Home,
        Icon::Refresh,
        Icon::Play,
        Icon::Pause,
        Icon::Info,
        Icon::Warning,
        Icon::Cpu,
        Icon::Memory,
        Icon::Clock,
        Icon::Power,
        Icon::Wifi,
        Icon::Volume,
        Icon::VolumeMute,
        Icon::Grid,
        Icon::Menu,
        Icon::More,
        Icon::Edit,
        Icon::Copy,
        Icon::Star,
        Icon::Sun,
        Icon::Moon,
        Icon::Download,
        Icon::Upload,
        Icon::Lock,
        Icon::User,
        Icon::Eye,
        Icon::Calculator,
        Icon::Note,
        Icon::Network,
        Icon::Yarix,
        Icon::Counter,
        Icon::Agent,
        Icon::Navigator,
        Icon::Browser,
        Icon::Monitor,
        Icon::Drive,
        Icon::Eject,
    ];

    /// Stable lower-case names (kebab-case of the variant), parallel to [`Icon::ALL`]: used
    /// by text configuration such as the desktop's `/etc/apps.conf`.
    const NAMES: &'static [&'static str] = &[
        "folder",
        "file",
        "file-text",
        "image",
        "terminal",
        "settings",
        "search",
        "close",
        "minimize",
        "maximize",
        "chevron-left",
        "chevron-right",
        "chevron-up",
        "chevron-down",
        "arrow-left",
        "arrow-right",
        "arrow-up",
        "arrow-down",
        "plus",
        "minus",
        "check",
        "trash",
        "home",
        "refresh",
        "play",
        "pause",
        "info",
        "warning",
        "cpu",
        "memory",
        "clock",
        "power",
        "wifi",
        "volume",
        "volume-mute",
        "grid",
        "menu",
        "more",
        "edit",
        "copy",
        "star",
        "sun",
        "moon",
        "download",
        "upload",
        "lock",
        "user",
        "eye",
        "calculator",
        "note",
        "network",
        "yarix",
        "counter",
        "agent",
        "navigator",
        "browser",
        "monitor",
        "drive",
        "eject",
    ];

    /// The icon's stable name, e.g. `"file-text"` for [`Icon::FileText`].
    pub fn name(self) -> &'static str {
        Icon::ALL.iter().position(|&i| i == self).map_or("", |k| Icon::NAMES[k])
    }

    /// The icon called `name` ([`Icon::name`]; ASCII case and `-`/`_` are not significant).
    pub fn from_name(name: &str) -> Option<Icon> {
        let same = |a: &str| {
            let norm = |c: u8| if c == b'_' { b'-' } else { c.to_ascii_lowercase() };
            a.len() == name.len() && a.bytes().zip(name.bytes()).all(|(x, y)| x == norm(y))
        };
        Icon::NAMES.iter().position(|n| same(n)).map(|k| Icon::ALL[k])
    }
}

/// One drawing operation of an icon, in 24-unit grid coordinates.
pub enum IconOp {
    /// Fill the path (non-zero rule).
    Fill(Path),
    /// Stroke the path with round caps/joins, width in grid units.
    Stroke(Path, f32),
}

/// Draw each glyph as connected traces on the same 24-unit grid.
pub fn icon_ops(icon: Icon, ops: &mut Vec<IconOp>) {
    use Icon::*;
    let traces: &[&[(u8, u8)]] = match icon {
        Folder => &[
            &[(3, 6), (9, 6), (12, 9), (21, 9), (21, 17), (18, 20), (3, 20), (3, 6)],
            &[(3, 12), (10, 12), (13, 9)],
        ],
        File => &[
            &[(5, 3), (15, 3), (20, 8), (20, 18), (17, 21), (5, 21), (5, 3)],
            &[(15, 3), (15, 8), (20, 8)],
        ],
        FileText => &[
            &[(5, 3), (15, 3), (20, 8), (20, 18), (17, 21), (5, 21), (5, 3)],
            &[(15, 3), (15, 8), (20, 8)],
            &[(8, 12), (16, 12)],
            &[(8, 16), (13, 16)],
        ],
        Image => &[
            &[(3, 5), (18, 5), (21, 8), (21, 19), (3, 19), (3, 5)],
            &[(3, 16), (9, 10), (16, 17)],
            &[(13, 14), (16, 11), (21, 16)],
        ],
        Terminal => &[
            &[(3, 5), (18, 5), (21, 8), (21, 19), (6, 19), (3, 16), (3, 5)],
            &[(7, 9), (10, 12), (7, 15)],
            &[(13, 15), (17, 15)],
        ],
        Settings => &[
            &[(3, 6), (7, 6)],
            &[(13, 6), (21, 6)],
            &[(7, 4), (13, 4), (13, 8), (7, 8), (7, 4)],
            &[(3, 16), (13, 16)],
            &[(19, 16), (21, 16)],
            &[(13, 14), (19, 14), (19, 18), (13, 18), (13, 14)],
        ],
        Search => &[
            &[(7, 3), (13, 3), (17, 7), (17, 12), (13, 16), (7, 16), (3, 12), (3, 7), (7, 3)],
            &[(15, 15), (21, 21)],
        ],
        Close => &[
            &[(5, 6), (7, 6), (18, 17)],
            &[(18, 6), (7, 17), (5, 17)],
        ],
        Minimize => &[
            &[(4, 16), (16, 16), (19, 13)],
        ],
        Maximize => &[
            &[(5, 5), (16, 5), (19, 8), (19, 19), (5, 19), (5, 5)],
        ],
        ChevronLeft => &[
            &[(15, 5), (8, 12), (15, 19), (17, 19)],
        ],
        ChevronRight => &[
            &[(7, 5), (9, 5), (16, 12), (9, 19)],
        ],
        ChevronUp => &[
            &[(4, 15), (12, 7), (20, 15)],
        ],
        ChevronDown => &[
            &[(4, 9), (12, 17), (20, 9)],
        ],
        ArrowLeft => &[
            &[(10, 5), (3, 12), (10, 19)],
            &[(3, 12), (17, 12), (20, 9)],
        ],
        ArrowRight => &[
            &[(14, 5), (21, 12), (14, 19)],
            &[(21, 12), (7, 12), (4, 15)],
        ],
        ArrowUp => &[
            &[(5, 10), (12, 3), (19, 10)],
            &[(12, 3), (12, 17), (15, 20)],
        ],
        ArrowDown => &[
            &[(5, 14), (12, 21), (19, 14)],
            &[(12, 21), (12, 7), (9, 4)],
        ],
        Plus => &[
            &[(12, 4), (12, 20)],
            &[(4, 12), (20, 12)],
        ],
        Minus => &[
            &[(4, 12), (20, 12)],
        ],
        Check => &[
            &[(3, 12), (9, 18), (11, 18), (21, 6)],
        ],
        Trash => &[
            &[(3, 7), (21, 7)],
            &[(8, 7), (10, 4), (15, 4), (17, 7)],
            &[(6, 7), (6, 18), (9, 21), (18, 21), (18, 7)],
            &[(10, 11), (10, 16)],
            &[(14, 11), (14, 16)],
        ],
        Home => &[
            &[(2, 11), (10, 3), (14, 3), (22, 11)],
            &[(5, 9), (5, 20), (10, 20), (10, 14), (14, 14), (14, 20), (19, 20), (19, 9)],
        ],
        Refresh => &[
            &[(20, 10), (15, 5), (8, 5), (4, 9), (4, 15), (8, 19), (15, 19), (19, 15)],
            &[(20, 4), (20, 10), (14, 10)],
        ],
        Play => &[
            &[(7, 4), (10, 4), (20, 12), (10, 20), (7, 20), (7, 4)],
        ],
        Pause => &[
            &[(6, 5), (9, 5), (9, 19), (6, 19), (6, 5)],
            &[(15, 5), (18, 5), (18, 19), (15, 19), (15, 5)],
        ],
        Info => &[
            &[(7, 3), (17, 3), (21, 7), (21, 17), (17, 21), (7, 21), (3, 17), (3, 7), (7, 3)],
            &[(10, 11), (12, 11), (12, 17), (15, 17)],
            &[(12, 7), (13, 7)],
        ],
        Warning => &[
            &[(11, 3), (13, 3), (22, 18), (20, 20), (4, 20), (2, 18), (11, 3)],
            &[(12, 8), (12, 13)],
            &[(12, 16), (12, 17)],
        ],
        Cpu => &[
            &[(6, 6), (15, 6), (18, 9), (18, 18), (6, 18), (6, 6)],
            &[(9, 3), (9, 6)],
            &[(14, 3), (14, 6)],
            &[(9, 18), (9, 21)],
            &[(14, 18), (14, 21)],
            &[(3, 10), (6, 10)],
            &[(3, 15), (6, 15)],
            &[(18, 10), (21, 10)],
            &[(18, 15), (21, 15)],
            &[(10, 10), (14, 14), (10, 14), (10, 10)],
        ],
        Memory => &[
            &[(2, 6), (18, 6), (22, 10), (22, 16), (2, 16), (2, 6)],
            &[(6, 10), (8, 10), (8, 12), (6, 12), (6, 10)],
            &[(13, 10), (16, 10), (16, 12), (13, 12), (13, 10)],
            &[(6, 16), (6, 20)],
            &[(11, 16), (11, 20)],
            &[(16, 16), (16, 20)],
        ],
        Clock => &[
            &[(8, 3), (16, 3), (21, 8), (21, 16), (16, 21), (8, 21), (3, 16), (3, 8), (8, 3)],
            &[(12, 6), (12, 12), (16, 14)],
        ],
        Power => &[
            &[(7, 5), (3, 9), (3, 15), (8, 20), (16, 20), (21, 15), (21, 9), (17, 5)],
            &[(12, 2), (12, 12)],
        ],
        Wifi => &[
            &[(2, 8), (7, 4), (17, 4), (22, 8)],
            &[(5, 12), (9, 9), (15, 9), (19, 12)],
            &[(8, 16), (10, 14), (14, 14), (16, 16)],
            &[(11, 19), (13, 19)],
        ],
        Volume => &[
            &[(3, 9), (7, 9), (12, 4), (12, 20), (7, 15), (3, 15), (3, 9)],
            &[(15, 9), (18, 12), (15, 15)],
            &[(18, 5), (22, 9), (22, 15), (18, 19)],
        ],
        VolumeMute => &[
            &[(3, 9), (7, 9), (12, 4), (12, 20), (7, 15), (3, 15), (3, 9)],
            &[(16, 9), (22, 15)],
            &[(22, 9), (16, 15)],
        ],
        Grid => &[
            &[(3, 4), (12, 4), (12, 10), (3, 10), (3, 4)],
            &[(16, 4), (20, 4), (20, 10), (16, 10), (16, 4)],
            &[(3, 14), (8, 14), (8, 20), (3, 20), (3, 14)],
            &[(12, 14), (20, 14), (20, 17), (17, 20), (12, 20), (12, 14)],
        ],
        Menu => &[
            &[(3, 6), (20, 6)],
            &[(3, 12), (17, 12)],
            &[(3, 18), (13, 18)],
        ],
        More => &[
            &[(3, 11), (5, 13), (7, 11), (5, 9), (3, 11)],
            &[(10, 11), (12, 13), (14, 11), (12, 9), (10, 11)],
            &[(17, 11), (19, 13), (21, 11), (19, 9), (17, 11)],
        ],
        Edit => &[
            &[(4, 19), (5, 14), (16, 3), (21, 8), (10, 19), (4, 19)],
            &[(13, 6), (18, 11)],
            &[(14, 21), (21, 21)],
        ],
        Copy => &[
            &[(8, 8), (17, 8), (21, 12), (21, 21), (8, 21), (8, 8)],
            &[(5, 16), (3, 14), (3, 3), (14, 3), (16, 5)],
        ],
        Star => &[
            &[(12, 2), (15, 9), (22, 12), (15, 15), (12, 22), (9, 15), (2, 12), (9, 9), (12, 2)],
        ],
        Sun => &[
            &[(9, 7), (15, 7), (18, 12), (15, 17), (9, 17), (6, 12), (9, 7)],
            &[(12, 2), (12, 4)],
            &[(12, 20), (12, 22)],
            &[(2, 12), (4, 12)],
            &[(20, 12), (22, 12)],
            &[(4, 4), (6, 6)],
            &[(18, 18), (20, 20)],
            &[(18, 6), (20, 4)],
            &[(4, 20), (6, 18)],
        ],
        Moon => &[
            &[(10, 3), (8, 9), (10, 14), (15, 17), (21, 16), (17, 21), (9, 21), (3, 15), (3, 9), (7, 4), (10, 3)],
        ],
        Download => &[
            &[(12, 3), (12, 15)],
            &[(7, 10), (12, 15), (17, 10)],
            &[(3, 15), (3, 18), (6, 21), (21, 21), (21, 16)],
        ],
        Upload => &[
            &[(12, 15), (12, 3)],
            &[(7, 8), (12, 3), (17, 8)],
            &[(3, 15), (3, 18), (6, 21), (21, 21), (21, 16)],
        ],
        Lock => &[
            &[(5, 10), (19, 10), (19, 18), (16, 21), (5, 21), (5, 10)],
            &[(8, 10), (8, 6), (11, 3), (14, 3), (17, 6), (17, 10)],
            &[(12, 14), (12, 17)],
        ],
        User => &[
            &[(9, 3), (15, 3), (17, 5), (17, 9), (14, 12), (10, 12), (7, 9), (7, 5), (9, 3)],
            &[(3, 21), (3, 18), (7, 15), (17, 15), (21, 18), (21, 21)],
        ],
        Eye => &[
            &[(2, 12), (8, 6), (16, 6), (22, 12), (16, 18), (8, 18), (2, 12)],
            &[(9, 12), (12, 9), (15, 12), (12, 15), (9, 12)],
        ],
        Calculator => &[
            &[(5, 3), (16, 3), (20, 7), (20, 21), (5, 21), (5, 3)],
            &[(8, 8), (16, 8)],
            &[(8, 12), (10, 12)],
            &[(14, 12), (16, 12)],
            &[(8, 16), (10, 16)],
            &[(14, 16), (16, 16)],
        ],
        Note => &[
            &[(5, 3), (19, 3), (19, 15), (13, 21), (5, 21), (5, 3)],
            &[(13, 21), (13, 15), (19, 15)],
            &[(8, 7), (15, 7)],
            &[(8, 11), (13, 11)],
        ],
        Counter => &[
            &[(3, 5), (18, 5), (21, 8), (21, 19), (3, 19), (3, 5)],
            &[(6, 10), (9, 8), (9, 16)],
            &[(13, 9), (17, 9), (17, 12), (13, 16), (18, 16)],
        ],
        Agent => &[
            &[(4, 10), (8, 6), (16, 6), (20, 10), (20, 17), (17, 20), (7, 20), (4, 17), (4, 10)],
            &[(12, 6), (12, 2), (16, 2)],
            &[(7, 11), (10, 11)],
            &[(14, 11), (17, 11)],
            &[(9, 16), (15, 16)],
        ],
        Navigator => &[
            &[(2, 4), (18, 4), (22, 8), (22, 20), (2, 20), (2, 4)],
            &[(12, 4), (12, 20)],
            &[(5, 8), (9, 8)],
            &[(5, 12), (8, 12)],
            &[(15, 10), (18, 13), (15, 16)],
        ],
        Browser => &[
            &[(8, 3), (16, 3), (21, 8), (21, 15), (15, 21), (8, 21), (3, 16), (3, 8), (8, 3)],
            &[(12, 3), (8, 9), (8, 15), (12, 21), (16, 15), (16, 9), (12, 3)],
            &[(3, 12), (21, 12)],
        ],
        Eject => &[&[(4, 14), (12, 5), (20, 14), (4, 14)], &[(4, 19), (20, 19)]],
        Drive => &[
            &[(3, 13), (6, 5), (18, 5), (21, 13), (21, 19), (3, 19), (3, 13), (21, 13)],
            &[(15, 16), (18, 16)],
        ],
        Monitor => &[
            &[(3, 4), (18, 4), (21, 7), (21, 17), (3, 17), (3, 4)],
            &[(5, 12), (8, 12), (10, 8), (13, 14), (15, 10), (19, 10)],
            &[(12, 17), (12, 21)],
            &[(7, 21), (17, 21)],
        ],
        Yarix => &[
            &[(4, 4), (17, 4), (20, 7), (20, 20), (4, 20), (4, 4)],
            &[(8, 8), (12, 12), (16, 8)],
            &[(12, 12), (12, 17)],
            &[(2, 9), (4, 9)], &[(2, 15), (4, 15)],
            &[(20, 9), (22, 9)], &[(20, 15), (22, 15)],
            &[(9, 2), (9, 4)], &[(15, 2), (15, 4)],
            &[(9, 20), (9, 22)], &[(15, 20), (15, 22)],
        ],
        Network => &[
            &[(9, 3), (15, 3), (15, 8), (9, 8), (9, 3)],
            &[(12, 8), (12, 11)],
            &[(5, 15), (5, 13), (7, 11), (17, 11), (19, 13), (19, 15)],
            &[(2, 15), (8, 15), (8, 20), (2, 20), (2, 15)],
            &[(16, 15), (22, 15), (22, 20), (16, 20), (16, 15)],
        ],
    };
    let mut path = Path::new();
    for trace in traces {
        if let Some((&(x, y), rest)) = trace.split_first() {
            path.move_to(x.into(), y.into());
            for &(x, y) in rest {
                path.line_to(x.into(), y.into());
            }
        }
    }
    ops.push(IconOp::Stroke(path, 2.0));
}

/// Rasterizes `icon` at `size` pixels into a coverage mask (`size × size`).
pub fn rasterize_icon(icon: Icon, size: i32, raster: &mut Rasterizer) -> Mask {
    let size = size.clamp(1, 512);
    let mut ops = Vec::new();
    icon_ops(icon, &mut ops);
    // Render white-on-transparent, then keep the alpha channel as coverage.
    let mut surf = Surface::new(size, size);
    {
        let mut c = surf.canvas();
        let s = size as f32 / 24.0;
        let xf = Transform::scale(s, s);
        for op in &ops {
            match op {
                IconOp::Fill(path) => raster.fill_path(&mut c, path, &xf, Color::WHITE),
                // Never thinner than ~1.15 px, or small icons turn grey and blurry.
                IconOp::Stroke(path, w) => raster.stroke_path(&mut c, path, &xf, (w * s).max(1.15), Color::WHITE),
            }
        }
    }
    let data = surf.pixels().iter().map(|&px| (px >> 24) as u8).collect();
    Mask::from_vec(size, size, data).unwrap_or_default()
}

/// Rasterized icon masks keyed by (icon, pixel size). Colour is applied when drawing, so one
/// entry serves every colour; drawing a cached icon is one masked blend.
#[derive(Default)]
pub struct IconCache {
    entries: Vec<(Icon, u16, Mask)>,
    raster: Rasterizer,
}

impl IconCache {
    /// An empty cache.
    pub fn new() -> IconCache {
        IconCache::default()
    }

    /// Number of cached masks.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// True if nothing is cached.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The mask of `icon` at `size` px (rasterized on first use).
    pub fn get(&mut self, icon: Icon, size: i32) -> &Mask {
        let size = size.clamp(1, 512);
        let key = size as u16;
        let i = match self.entries.iter().position(|(i, s, _)| *i == icon && *s == key) {
            Some(i) => i,
            None => {
                let m = rasterize_icon(icon, size, &mut self.raster);
                self.entries.push((icon, key, m));
                self.entries.len() - 1
            }
        };
        &self.entries[i].2
    }

    /// Draws `icon` at `size` px with its top-left at `at`.
    pub fn draw(&mut self, canvas: &mut Canvas<'_>, icon: Icon, at: Point, size: i32, color: Color) {
        let m = self.get(icon, size);
        canvas.fill_mask(m, at, color);
    }

    /// Draws `icon` centred in `r`.
    pub fn draw_centered(&mut self, canvas: &mut Canvas<'_>, icon: Icon, r: Rect, size: i32, color: Color) {
        let at = Point::new(r.x + (r.w - size) / 2, r.y + (r.h - size) / 2);
        self.draw(canvas, icon, at, size, color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_has_ink_inside_the_box() {
        let mut r = Rasterizer::new();
        for &icon in Icon::ALL {
            for size in [16, 24] {
                let m = rasterize_icon(icon, size, &mut r);
                let ink: u32 = m.data().iter().map(|&v| v as u32).sum();
                assert!(ink > 255 * 6, "{icon:?} at {size} has almost no ink");
                // Nothing touches the outermost ring of pixels heavily (icons keep a margin).
                let edge: u32 = (0..size).map(|i| m.get(i, 0) as u32 + m.get(0, i) as u32).sum();
                assert!(edge < 255 * 4, "{icon:?} at {size} touches the edge");
            }
        }
    }

    #[test]
    fn cache_reuses_masks() {
        let mut c = IconCache::new();
        let mut s = Surface::new(40, 40);
        c.draw(&mut s.canvas(), Icon::Home, Point::new(0, 0), 16, Color::BLACK);
        c.draw(&mut s.canvas(), Icon::Home, Point::new(20, 0), 16, Color::WHITE);
        assert_eq!(c.len(), 1);
        c.draw(&mut s.canvas(), Icon::Home, Point::new(0, 20), 20, Color::BLACK);
        assert_eq!(c.len(), 2);
    }

    #[test]
    fn names_round_trip() {
        assert_eq!(Icon::NAMES.len(), Icon::ALL.len());
        for &icon in Icon::ALL {
            let n = icon.name();
            assert!(!n.is_empty() && n.bytes().all(|c| c.is_ascii_lowercase() || c == b'-'));
            assert_eq!(Icon::from_name(n), Some(icon));
            // Debug name without the dashes matches too, ignoring case.
            let dbg = std::format!("{icon:?}");
            assert_eq!(n.replace('-', ""), dbg.to_lowercase());
        }
        assert_eq!(Icon::from_name("File_Text"), Some(Icon::FileText));
        assert_eq!(Icon::from_name("nope"), None);
        assert_eq!(Icon::from_name(""), None);
    }
}
