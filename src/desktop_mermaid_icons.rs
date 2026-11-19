//! Icons (mm-polish): a small set of original line drawings for the icon
//! names diagrams use most (`fa:fa-user`, `icon: "fa:database"`, mind map
//! `::icon(fa fa-book)`), and a neutral glyph for every other name. Nothing
//! is fetched and no icon font is used; brand logos get the neutral glyph.
use super::egui::{pos2, Pos2, Rect, Vec2};
use super::ShapeKind;
use std::f32::consts::PI;

/// One part of a glyph: its shape, whether it is filled (else stroked) and
/// its stroke width.
#[derive(Clone, Debug)]
pub(crate) struct Part {
    pub kind: ShapeKind,
    pub fill: bool,
    pub width: f32,
}

/// Parts on a 10 × 10 grid (y down).
enum P {
    /// Circle: centre, radius, filled.
    C(f32, f32, f32, bool),
    /// Closed polygon, filled.
    F(&'static [(f32, f32)]),
    /// Closed polygon, stroked.
    O(&'static [(f32, f32)]),
    /// Open polyline.
    L(&'static [(f32, f32)]),
    /// Arc: centre, radius, start and end angles in degrees (0 = right,
    /// clockwise, y down).
    A(f32, f32, f32, f32, f32),
    /// Stroked ellipse: centre, radii.
    E(f32, f32, f32, f32),
}
use P::*;

/// The icon's own name without its pack (`fa:fa-user` → `user`).
pub(crate) fn base_name(name: &str) -> String {
    let n = name.trim().trim_matches('"').trim();
    let n = n.rsplit([':', ' ']).next().unwrap_or(n);
    let n = n.strip_prefix("fa-").unwrap_or(n);
    let n = n.strip_prefix("mdi-").unwrap_or(n);
    n.to_ascii_lowercase()
}

fn parts(name: &str) -> Option<&'static [P]> {
    Some(match name {
        "user" | "user-alt" | "person" | "user-large" => &[
            C(5.0, 3.0, 2.1, true),
            F(&[
                (1.4, 9.6),
                (1.8, 7.3),
                (3.2, 6.0),
                (6.8, 6.0),
                (8.2, 7.3),
                (8.6, 9.6),
            ]),
        ],
        "users" | "user-group" | "people" | "group" => &[
            C(3.6, 3.4, 1.6, true),
            F(&[
                (0.4, 8.6),
                (0.8, 6.8),
                (1.9, 5.8),
                (5.3, 5.8),
                (6.4, 6.8),
                (6.8, 8.6),
            ]),
            C(6.9, 2.8, 1.5, true),
            F(&[
                (7.3, 5.3),
                (8.6, 5.3),
                (9.4, 6.3),
                (9.7, 8.0),
                (7.6, 8.0),
                (7.4, 6.6),
            ]),
        ],
        "user-circle" | "circle-user" => &[
            C(5.0, 5.0, 4.4, false),
            C(5.0, 3.9, 1.6, true),
            F(&[(2.4, 8.2), (3.2, 6.6), (6.8, 6.6), (7.6, 8.2), (5.0, 9.2)]),
        ],
        "home" | "house" => &[
            L(&[(0.8, 5.2), (5.0, 1.2), (9.2, 5.2)]),
            L(&[(2.2, 4.0), (2.2, 9.0), (7.8, 9.0), (7.8, 4.0)]),
            O(&[(4.1, 9.0), (4.1, 6.2), (5.9, 6.2), (5.9, 9.0)]),
        ],
        "cog" | "cogs" | "gear" | "gears" | "settings" | "wrench" | "screwdriver-wrench" => &[
            C(5.0, 5.0, 2.8, false),
            C(5.0, 5.0, 1.0, true),
            L(&[(5.0, 0.6), (5.0, 2.2)]),
            L(&[(5.0, 7.8), (5.0, 9.4)]),
            L(&[(0.6, 5.0), (2.2, 5.0)]),
            L(&[(7.8, 5.0), (9.4, 5.0)]),
            L(&[(1.9, 1.9), (3.0, 3.0)]),
            L(&[(7.0, 7.0), (8.1, 8.1)]),
            L(&[(8.1, 1.9), (7.0, 3.0)]),
            L(&[(3.0, 7.0), (1.9, 8.1)]),
        ],
        "database" | "db" | "hdd" | "hard-drive" => &[
            E(5.0, 2.2, 3.6, 1.3),
            L(&[(1.4, 2.2), (1.4, 7.8)]),
            L(&[(8.6, 2.2), (8.6, 7.8)]),
            A(5.0, 7.8, 3.6, 0.0, 180.0),
            A(5.0, 5.0, 3.6, 20.0, 160.0),
        ],
        "server" => &[
            O(&[(1.2, 1.4), (8.8, 1.4), (8.8, 4.6), (1.2, 4.6)]),
            O(&[(1.2, 5.4), (8.8, 5.4), (8.8, 8.6), (1.2, 8.6)]),
            C(7.2, 3.0, 0.5, true),
            C(7.2, 7.0, 0.5, true),
            L(&[(2.6, 3.0), (5.0, 3.0)]),
            L(&[(2.6, 7.0), (5.0, 7.0)]),
        ],
        "cloud" | "cloud-arrow-up" | "cloud-upload" | "cloud-download" => &[
            A(3.4, 6.0, 2.0, 90.0, 270.0),
            A(4.9, 3.9, 2.4, 180.0, 330.0),
            A(7.3, 5.6, 1.9, 270.0, 450.0),
            L(&[(3.4, 8.0), (7.3, 7.5)]),
        ],
        "envelope" | "mail" | "email" | "envelope-o" | "at" | "inbox" => &[
            O(&[(0.8, 2.2), (9.2, 2.2), (9.2, 7.8), (0.8, 7.8)]),
            L(&[(0.8, 2.4), (5.0, 5.6), (9.2, 2.4)]),
        ],
        "lock" | "shield-halved" => &[
            A(5.0, 4.4, 2.2, 180.0, 360.0),
            L(&[(2.8, 4.4), (2.8, 5.2)]),
            L(&[(7.2, 4.4), (7.2, 5.2)]),
            F(&[(1.8, 5.0), (8.2, 5.0), (8.2, 9.4), (1.8, 9.4)]),
        ],
        "unlock" | "lock-open" | "unlock-alt" => &[
            A(6.8, 3.2, 2.0, 180.0, 360.0),
            L(&[(4.8, 3.2), (4.8, 5.2)]),
            F(&[(0.8, 5.0), (6.8, 5.0), (6.8, 9.4), (0.8, 9.4)]),
        ],
        "key" => &[
            C(3.2, 5.0, 2.2, false),
            L(&[(5.4, 5.0), (9.4, 5.0)]),
            L(&[(8.2, 5.0), (8.2, 6.8)]),
            L(&[(6.8, 5.0), (6.8, 6.4)]),
        ],
        "check" | "check-mark" | "tick" | "done" => &[L(&[(1.6, 5.2), (4.0, 7.6), (8.6, 2.6)])],
        "check-circle" | "circle-check" | "check-square" | "square-check" => &[
            C(5.0, 5.0, 4.3, false),
            L(&[(2.8, 5.2), (4.4, 6.8), (7.4, 3.6)]),
        ],
        "times" | "xmark" | "close" | "x" | "remove" => {
            &[L(&[(2.2, 2.2), (7.8, 7.8)]), L(&[(7.8, 2.2), (2.2, 7.8)])]
        }
        "times-circle" | "circle-xmark" | "circle-x" => &[
            C(5.0, 5.0, 4.3, false),
            L(&[(3.3, 3.3), (6.7, 6.7)]),
            L(&[(6.7, 3.3), (3.3, 6.7)]),
        ],
        "plus" | "add" => &[L(&[(5.0, 1.6), (5.0, 8.4)]), L(&[(1.6, 5.0), (8.4, 5.0)])],
        "minus" | "subtract" => &[L(&[(1.6, 5.0), (8.4, 5.0)])],
        "plus-circle" | "circle-plus" => &[
            C(5.0, 5.0, 4.3, false),
            L(&[(5.0, 2.8), (5.0, 7.2)]),
            L(&[(2.8, 5.0), (7.2, 5.0)]),
        ],
        "star" | "star-o" | "favorite" => &[F(&[
            (5.0, 0.6),
            (6.2, 3.6),
            (9.4, 3.8),
            (6.9, 5.9),
            (7.8, 9.2),
            (5.0, 7.4),
            (2.2, 9.2),
            (3.1, 5.9),
            (0.6, 3.8),
            (3.8, 3.6),
        ])],
        "heart" | "heart-o" | "like" => &[F(&[
            (5.0, 9.0),
            (1.3, 5.3),
            (0.8, 3.6),
            (1.6, 1.9),
            (3.2, 1.4),
            (5.0, 2.8),
            (6.8, 1.4),
            (8.4, 1.9),
            (9.2, 3.6),
            (8.7, 5.3),
        ])],
        "bell" | "notification" => &[
            O(&[
                (2.2, 7.4),
                (2.8, 3.6),
                (4.0, 2.2),
                (6.0, 2.2),
                (7.2, 3.6),
                (7.8, 7.4),
            ]),
            L(&[(1.2, 7.4), (8.8, 7.4)]),
            A(5.0, 7.8, 1.1, 0.0, 180.0),
        ],
        "search" | "magnifying-glass" | "find" | "zoom" => {
            &[C(4.2, 4.2, 3.0, false), L(&[(6.4, 6.4), (9.2, 9.2)])]
        }
        "file" | "file-alt" | "file-text" | "file-lines" | "document" | "file-o" | "page"
        | "file-code" | "file-pdf" => &[
            O(&[(2.0, 0.8), (6.2, 0.8), (8.2, 2.8), (8.2, 9.2), (2.0, 9.2)]),
            L(&[(6.2, 0.8), (6.2, 2.8), (8.2, 2.8)]),
            L(&[(3.4, 5.0), (6.8, 5.0)]),
            L(&[(3.4, 7.0), (6.8, 7.0)]),
        ],
        "folder" | "folder-open" | "folder-o" | "directory" => &[O(&[
            (0.8, 2.0),
            (3.8, 2.0),
            (4.8, 3.2),
            (9.2, 3.2),
            (9.2, 8.6),
            (0.8, 8.6),
        ])],
        "book" | "book-open" | "address-book" => &[
            O(&[(5.0, 2.4), (8.8, 1.6), (8.8, 8.0), (5.0, 8.8)]),
            O(&[(5.0, 2.4), (1.2, 1.6), (1.2, 8.0), (5.0, 8.8)]),
        ],
        "calendar" | "calendar-alt" | "calendar-days" | "date" => &[
            O(&[(1.0, 2.0), (9.0, 2.0), (9.0, 9.0), (1.0, 9.0)]),
            L(&[(1.0, 4.2), (9.0, 4.2)]),
            L(&[(3.2, 0.8), (3.2, 2.8)]),
            L(&[(6.8, 0.8), (6.8, 2.8)]),
            C(3.4, 6.4, 0.5, true),
            C(5.0, 6.4, 0.5, true),
            C(6.6, 6.4, 0.5, true),
        ],
        "clock" | "clock-o" | "time" | "hourglass" | "stopwatch" => &[
            C(5.0, 5.0, 4.3, false),
            L(&[(5.0, 2.2), (5.0, 5.0), (7.0, 6.4)]),
        ],
        "phone" | "phone-alt" | "telephone" => &[
            O(&[(3.0, 0.8), (7.0, 0.8), (7.0, 9.2), (3.0, 9.2)]),
            L(&[(4.4, 1.8), (5.6, 1.8)]),
            C(5.0, 8.0, 0.5, true),
        ],
        "mobile" | "mobile-alt" | "mobile-screen" | "tablet" | "smartphone" => &[
            O(&[(2.8, 0.6), (7.2, 0.6), (7.2, 9.4), (2.8, 9.4)]),
            L(&[(2.8, 7.8), (7.2, 7.8)]),
            C(5.0, 8.6, 0.45, true),
        ],
        "laptop" | "laptop-code" => &[
            O(&[(1.8, 2.0), (8.2, 2.0), (8.2, 6.6), (1.8, 6.6)]),
            O(&[(0.4, 7.4), (9.6, 7.4), (8.8, 8.6), (1.2, 8.6)]),
        ],
        "desktop" | "display" | "computer" | "tv" | "monitor" | "television" => &[
            O(&[(0.8, 1.2), (9.2, 1.2), (9.2, 7.0), (0.8, 7.0)]),
            L(&[(5.0, 7.0), (5.0, 8.8)]),
            L(&[(3.0, 8.8), (7.0, 8.8)]),
        ],
        "globe" | "earth" | "globe-americas" | "earth-americas" | "world" | "web" | "internet"
        | "language" => &[
            C(5.0, 5.0, 4.3, false),
            E(5.0, 5.0, 1.8, 4.3),
            L(&[(0.7, 5.0), (9.3, 5.0)]),
            A(5.0, -2.2, 8.0, 63.0, 117.0),
            A(5.0, 12.2, 8.0, 243.0, 297.0),
        ],
        "link" | "chain" | "paperclip" => &[
            O(&[(0.8, 4.0), (5.6, 4.0), (5.6, 6.0), (0.8, 6.0)]),
            O(&[(4.4, 4.0), (9.2, 4.0), (9.2, 6.0), (4.4, 6.0)]),
        ],
        "ban" | "block" | "forbidden" | "circle-slash" => {
            &[C(5.0, 5.0, 4.2, false), L(&[(2.0, 2.0), (8.0, 8.0)])]
        }
        "spinner" | "circle-notch" | "loader" | "sync-alt" => &[
            C(5.0, 1.2, 0.9, true),
            C(7.7, 2.3, 0.8, true),
            C(8.8, 5.0, 0.75, true),
            C(7.7, 7.7, 0.7, true),
            C(5.0, 8.8, 0.65, true),
            C(2.3, 7.7, 0.6, true),
            C(1.2, 5.0, 0.55, true),
            C(2.3, 2.3, 0.5, true),
        ],
        "car" | "car-side" | "taxi" => &[
            O(&[
                (0.6, 7.0),
                (0.6, 5.0),
                (2.4, 4.6),
                (3.6, 2.8),
                (6.6, 2.8),
                (7.8, 4.6),
                (9.4, 5.0),
                (9.4, 7.0),
            ]),
            C(2.8, 7.4, 1.0, true),
            C(7.2, 7.4, 1.0, true),
        ],
        "truck" | "truck-fast" | "shipping-fast" | "van-shuttle" => &[
            O(&[(0.6, 2.4), (6.0, 2.4), (6.0, 7.2), (0.6, 7.2)]),
            O(&[(6.0, 4.0), (8.2, 4.0), (9.4, 5.6), (9.4, 7.2), (6.0, 7.2)]),
            C(2.4, 7.6, 1.0, true),
            C(7.6, 7.6, 1.0, true),
        ],
        "shopping-cart" | "cart-shopping" | "cart" | "basket" | "shopping-basket" | "shop"
        | "store" => &[
            L(&[
                (0.6, 1.4),
                (2.0, 1.4),
                (3.2, 6.6),
                (8.0, 6.6),
                (9.2, 2.8),
                (2.4, 2.8),
            ]),
            C(3.8, 8.4, 0.8, true),
            C(7.4, 8.4, 0.8, true),
        ],
        "code" | "file-code-o" | "brackets" => &[
            L(&[(3.4, 2.4), (0.8, 5.0), (3.4, 7.6)]),
            L(&[(6.6, 2.4), (9.2, 5.0), (6.6, 7.6)]),
            L(&[(5.8, 1.6), (4.2, 8.4)]),
        ],
        "terminal" | "console" | "square-terminal" => &[
            O(&[(0.6, 1.4), (9.4, 1.4), (9.4, 8.6), (0.6, 8.6)]),
            L(&[(2.2, 3.6), (4.0, 5.0), (2.2, 6.4)]),
            L(&[(4.8, 6.6), (7.4, 6.6)]),
        ],
        "wifi" | "signal" | "rss" | "broadcast-tower" | "tower-broadcast" => &[
            A(5.0, 8.4, 6.6, 225.0, 315.0),
            A(5.0, 8.4, 4.4, 225.0, 315.0),
            A(5.0, 8.4, 2.2, 225.0, 315.0),
            C(5.0, 8.4, 0.7, true),
        ],
        "bolt" | "flash" | "bolt-lightning" | "lightning" | "zap" | "energy" => &[F(&[
            (6.0, 0.4),
            (1.8, 5.6),
            (4.6, 5.6),
            (3.8, 9.6),
            (8.2, 4.2),
            (5.4, 4.2),
        ])],
        "flag" | "flag-o" | "flag-checkered" => &[
            L(&[(1.6, 0.6), (1.6, 9.6)]),
            F(&[(1.6, 1.0), (8.8, 2.6), (1.6, 5.4)]),
        ],
        "info" | "info-circle" | "circle-info" => &[
            C(5.0, 5.0, 4.3, false),
            C(5.0, 2.9, 0.55, true),
            L(&[(5.0, 4.4), (5.0, 7.6)]),
        ],
        "question" | "question-circle" | "circle-question" | "help" => &[
            C(5.0, 5.0, 4.3, false),
            A(5.0, 3.8, 1.5, 180.0, 400.0),
            L(&[(6.15, 4.8), (5.0, 5.6), (5.0, 6.4)]),
            C(5.0, 7.6, 0.5, true),
        ],
        "exclamation"
        | "exclamation-triangle"
        | "triangle-exclamation"
        | "warning"
        | "alert"
        | "exclamation-circle"
        | "circle-exclamation" => &[
            O(&[(5.0, 0.8), (9.4, 8.8), (0.6, 8.8)]),
            L(&[(5.0, 3.6), (5.0, 6.2)]),
            C(5.0, 7.4, 0.5, true),
        ],
        "arrow-right" | "long-arrow-right" | "arrow-right-long" | "chevron-right" | "next"
        | "forward" => &[
            L(&[(1.0, 5.0), (8.6, 5.0)]),
            L(&[(5.6, 2.0), (8.6, 5.0), (5.6, 8.0)]),
        ],
        "arrow-left" | "long-arrow-left" | "arrow-left-long" | "chevron-left" | "back"
        | "backward" => &[
            L(&[(9.0, 5.0), (1.4, 5.0)]),
            L(&[(4.4, 2.0), (1.4, 5.0), (4.4, 8.0)]),
        ],
        "arrow-up" | "chevron-up" | "long-arrow-up" => &[
            L(&[(5.0, 9.0), (5.0, 1.4)]),
            L(&[(2.0, 4.4), (5.0, 1.4), (8.0, 4.4)]),
        ],
        "arrow-down" | "chevron-down" | "long-arrow-down" => &[
            L(&[(5.0, 1.0), (5.0, 8.6)]),
            L(&[(2.0, 5.6), (5.0, 8.6), (8.0, 5.6)]),
        ],
        "play" | "play-circle" | "circle-play" | "video" | "film" => {
            &[F(&[(2.4, 1.2), (8.6, 5.0), (2.4, 8.8)])]
        }
        "pause" | "pause-circle" => &[
            F(&[(2.2, 1.4), (4.0, 1.4), (4.0, 8.6), (2.2, 8.6)]),
            F(&[(6.0, 1.4), (7.8, 1.4), (7.8, 8.6), (6.0, 8.6)]),
        ],
        "stop" | "square" | "stop-circle" => {
            &[F(&[(2.0, 2.0), (8.0, 2.0), (8.0, 8.0), (2.0, 8.0)])]
        }
        "camera" | "camera-alt" | "camera-retro" => &[
            O(&[
                (0.6, 3.0),
                (3.0, 3.0),
                (3.8, 1.8),
                (6.2, 1.8),
                (7.0, 3.0),
                (9.4, 3.0),
                (9.4, 8.6),
                (0.6, 8.6),
            ]),
            C(5.0, 5.8, 1.9, false),
        ],
        "image" | "images" | "picture" | "photo" | "picture-o" | "file-image" => &[
            O(&[(0.6, 1.4), (9.4, 1.4), (9.4, 8.6), (0.6, 8.6)]),
            L(&[(0.6, 8.0), (3.6, 4.6), (5.8, 6.8), (7.0, 5.6), (9.4, 7.8)]),
            C(7.0, 3.6, 0.9, true),
        ],
        "music" | "music-note" | "headphones" => &[
            L(&[(3.6, 7.8), (3.6, 1.6), (8.4, 0.8), (8.4, 7.0)]),
            C(2.6, 7.9, 1.2, true),
            C(7.4, 7.1, 1.2, true),
        ],
        "comment" | "comments" | "message" | "comment-alt" | "comment-dots" | "chat" => &[O(&[
            (0.8, 1.6),
            (9.2, 1.6),
            (9.2, 6.8),
            (4.6, 6.8),
            (2.2, 9.0),
            (2.6, 6.8),
            (0.8, 6.8),
        ])],
        "chart-bar" | "bar-chart" | "chart-simple" | "chart-column" | "poll" | "chart" => &[
            L(&[(0.8, 0.8), (0.8, 9.2), (9.2, 9.2)]),
            F(&[(2.4, 5.4), (3.8, 5.4), (3.8, 8.4), (2.4, 8.4)]),
            F(&[(5.0, 2.6), (6.4, 2.6), (6.4, 8.4), (5.0, 8.4)]),
            F(&[(7.6, 4.2), (9.0, 4.2), (9.0, 8.4), (7.6, 8.4)]),
        ],
        "chart-line" | "line-chart" | "chart-area" | "area-chart" | "arrow-trend-up" => &[
            L(&[(0.8, 0.8), (0.8, 9.2), (9.2, 9.2)]),
            L(&[(2.0, 7.2), (4.2, 4.4), (6.0, 6.0), (8.8, 2.2)]),
        ],
        "chart-pie" | "pie-chart" => &[
            C(4.6, 5.4, 3.8, false),
            L(&[(4.6, 1.6), (4.6, 5.4), (8.4, 5.4)]),
            O(&[(5.6, 0.6), (9.4, 0.6), (9.4, 4.4)]),
        ],
        "map-marker" | "map-marker-alt" | "location-dot" | "map-pin" | "location" | "marker"
        | "location-pin" => &[
            O(&[
                (5.0, 9.6),
                (2.0, 5.4),
                (1.6, 3.6),
                (2.6, 1.4),
                (5.0, 0.4),
                (7.4, 1.4),
                (8.4, 3.6),
                (8.0, 5.4),
            ]),
            C(5.0, 3.8, 1.3, true),
        ],
        "map" | "map-o" | "route" => &[
            O(&[
                (0.6, 2.0),
                (3.6, 1.0),
                (6.4, 2.0),
                (9.4, 1.0),
                (9.4, 8.0),
                (6.4, 9.0),
                (3.6, 8.0),
                (0.6, 9.0),
            ]),
            L(&[(3.6, 1.0), (3.6, 8.0)]),
            L(&[(6.4, 2.0), (6.4, 9.0)]),
        ],
        "tag" | "tags" | "label" | "bookmark" => &[
            O(&[(0.8, 1.0), (5.4, 1.0), (9.2, 4.8), (5.0, 9.0), (0.8, 5.2)]),
            C(3.0, 3.2, 0.7, true),
        ],
        "trash" | "trash-alt" | "trash-can" | "delete" | "bin" => &[
            L(&[(1.0, 2.4), (9.0, 2.4)]),
            L(&[(3.8, 2.4), (3.8, 1.0), (6.2, 1.0), (6.2, 2.4)]),
            O(&[(2.0, 2.4), (8.0, 2.4), (7.4, 9.4), (2.6, 9.4)]),
        ],
        "pencil" | "pencil-alt" | "pen" | "edit" | "pen-to-square" | "pencil-square" => &[
            O(&[(1.2, 8.8), (1.6, 6.6), (7.0, 1.2), (8.8, 3.0), (3.4, 8.4)]),
            L(&[(5.8, 2.4), (7.6, 4.2)]),
        ],
        "download" | "file-download" | "arrow-down-to-line" => &[
            L(&[(5.0, 0.8), (5.0, 6.6)]),
            L(&[(2.4, 4.2), (5.0, 6.8), (7.6, 4.2)]),
            L(&[(1.0, 7.4), (1.0, 9.2), (9.0, 9.2), (9.0, 7.4)]),
        ],
        "upload" | "file-upload" | "arrow-up-from-bracket" => &[
            L(&[(5.0, 7.2), (5.0, 1.2)]),
            L(&[(2.4, 3.8), (5.0, 1.2), (7.6, 3.8)]),
            L(&[(1.0, 7.4), (1.0, 9.2), (9.0, 9.2), (9.0, 7.4)]),
        ],
        "sync" | "refresh" | "rotate" | "redo" | "repeat" | "arrows-rotate" | "recycle"
        | "retweet" | "undo" => &[
            A(5.0, 5.0, 3.6, 200.0, 470.0),
            L(&[(3.4, 0.9), (5.2, 1.4), (4.2, 3.0)]),
        ],
        "power-off" | "power" | "plug" => {
            &[A(5.0, 5.4, 3.8, 300.0, 600.0), L(&[(5.0, 0.6), (5.0, 5.0)])]
        }
        "shield" | "shield-alt" | "security" | "user-shield" => &[O(&[
            (5.0, 0.6),
            (8.8, 2.0),
            (8.4, 6.0),
            (5.0, 9.4),
            (1.6, 6.0),
            (1.2, 2.0),
        ])],
        "sitemap" | "network-wired" | "diagram-project" | "project-diagram" | "share-alt"
        | "share-nodes" | "network" => &[
            O(&[(3.6, 0.8), (6.4, 0.8), (6.4, 3.0), (3.6, 3.0)]),
            O(&[(0.6, 7.0), (3.4, 7.0), (3.4, 9.2), (0.6, 9.2)]),
            O(&[(6.6, 7.0), (9.4, 7.0), (9.4, 9.2), (6.6, 9.2)]),
            L(&[(5.0, 3.0), (5.0, 5.0)]),
            L(&[(2.0, 7.0), (2.0, 5.0), (8.0, 5.0), (8.0, 7.0)]),
        ],
        "cube" | "box" | "cubes" | "package" | "box-open" | "boxes" => &[
            O(&[
                (5.0, 0.8),
                (9.0, 2.8),
                (9.0, 7.2),
                (5.0, 9.2),
                (1.0, 7.2),
                (1.0, 2.8),
            ]),
            L(&[(1.0, 2.8), (5.0, 4.8), (9.0, 2.8)]),
            L(&[(5.0, 4.8), (5.0, 9.2)]),
        ],
        "lightbulb" | "lightbulb-o" | "idea" | "bulb" => &[
            O(&[
                (3.4, 6.8),
                (2.0, 4.8),
                (2.0, 3.0),
                (3.4, 1.0),
                (6.6, 1.0),
                (8.0, 3.0),
                (8.0, 4.8),
                (6.6, 6.8),
            ]),
            L(&[(3.6, 8.0), (6.4, 8.0)]),
            L(&[(4.0, 9.2), (6.0, 9.2)]),
        ],
        "graduation-cap" | "school" | "university" | "building-columns" => &[
            O(&[(5.0, 1.6), (9.6, 4.0), (5.0, 6.4), (0.4, 4.0)]),
            L(&[(2.6, 5.2), (2.6, 7.6), (5.0, 8.8), (7.4, 7.6), (7.4, 5.2)]),
        ],
        "building" | "city" | "industry" | "warehouse" | "hospital" => &[
            O(&[(1.6, 0.8), (8.4, 0.8), (8.4, 9.2), (1.6, 9.2)]),
            C(3.6, 3.0, 0.5, true),
            C(6.4, 3.0, 0.5, true),
            C(3.6, 5.4, 0.5, true),
            C(6.4, 5.4, 0.5, true),
            O(&[(4.2, 9.2), (4.2, 7.4), (5.8, 7.4), (5.8, 9.2)]),
        ],
        "credit-card" | "money" | "money-bill" | "wallet" | "dollar" | "dollar-sign" | "coins"
        | "euro" | "euro-sign" => &[
            O(&[(0.6, 2.0), (9.4, 2.0), (9.4, 8.0), (0.6, 8.0)]),
            L(&[(0.6, 4.0), (9.4, 4.0)]),
            L(&[(1.8, 6.4), (4.0, 6.4)]),
        ],
        "eye" | "view" | "visibility" => &[
            A(5.0, 9.0, 6.0, 222.0, 318.0),
            A(5.0, 1.0, 6.0, 42.0, 138.0),
            C(5.0, 5.0, 1.6, true),
        ],
        "robot" | "android" | "microchip" | "brain" | "memory" => &[
            O(&[(1.6, 3.0), (8.4, 3.0), (8.4, 8.6), (1.6, 8.6)]),
            L(&[(5.0, 3.0), (5.0, 1.2)]),
            C(5.0, 1.0, 0.5, true),
            C(3.6, 5.4, 0.7, true),
            C(6.4, 5.4, 0.7, true),
            L(&[(3.6, 7.2), (6.4, 7.2)]),
        ],
        "rocket" | "paper-plane" | "plane" | "send" => &[
            O(&[(9.4, 0.6), (0.6, 4.4), (4.0, 5.6), (5.4, 9.4)]),
            L(&[(9.4, 0.6), (4.0, 5.6)]),
        ],
        "leaf" | "tree" | "seedling" | "pagelines" => &[
            O(&[
                (1.4, 8.6),
                (1.4, 4.6),
                (3.6, 2.0),
                (8.8, 1.2),
                (8.2, 6.0),
                (5.6, 8.4),
            ]),
            L(&[(1.0, 9.2), (6.0, 4.2)]),
        ],
        "sun" | "sun-o" | "brightness" => &[
            C(5.0, 5.0, 2.0, false),
            L(&[(5.0, 0.6), (5.0, 1.8)]),
            L(&[(5.0, 8.2), (5.0, 9.4)]),
            L(&[(0.6, 5.0), (1.8, 5.0)]),
            L(&[(8.2, 5.0), (9.4, 5.0)]),
            L(&[(1.9, 1.9), (2.7, 2.7)]),
            L(&[(7.3, 7.3), (8.1, 8.1)]),
            L(&[(8.1, 1.9), (7.3, 2.7)]),
            L(&[(2.7, 7.3), (1.9, 8.1)]),
        ],
        "moon" | "moon-o" => &[
            A(5.0, 5.0, 4.2, 60.0, 300.0),
            A(7.4, 5.0, 3.6, 120.0, 240.0),
        ],
        "fire" | "fire-flame" | "flame" | "hot" => &[O(&[
            (5.0, 0.6),
            (7.6, 4.0),
            (8.0, 6.4),
            (6.8, 8.8),
            (5.0, 9.4),
            (3.2, 8.8),
            (2.0, 6.4),
            (2.6, 4.2),
            (4.0, 5.2),
        ])],
        "list" | "list-ul" | "list-ol" | "bars" | "menu" | "tasks" | "list-check" => &[
            C(1.6, 2.4, 0.6, true),
            C(1.6, 5.0, 0.6, true),
            C(1.6, 7.6, 0.6, true),
            L(&[(3.4, 2.4), (9.0, 2.4)]),
            L(&[(3.4, 5.0), (9.0, 5.0)]),
            L(&[(3.4, 7.6), (9.0, 7.6)]),
        ],
        "table" | "table-cells" | "th" | "grid" => &[
            O(&[(0.8, 1.4), (9.2, 1.4), (9.2, 8.6), (0.8, 8.6)]),
            L(&[(0.8, 3.8), (9.2, 3.8)]),
            L(&[(0.8, 6.2), (9.2, 6.2)]),
            L(&[(3.6, 1.4), (3.6, 8.6)]),
            L(&[(6.4, 1.4), (6.4, 8.6)]),
        ],
        "filter" | "funnel" => &[O(&[
            (0.8, 1.2),
            (9.2, 1.2),
            (6.0, 5.2),
            (6.0, 9.0),
            (4.0, 8.0),
            (4.0, 5.2),
        ])],
        "thumbs-up" | "thumbs-o-up" => &[
            O(&[
                (3.2, 4.4),
                (5.4, 0.8),
                (6.4, 1.2),
                (5.8, 3.8),
                (9.0, 3.8),
                (8.2, 9.0),
                (3.2, 9.0),
            ]),
            O(&[(0.8, 4.4), (3.2, 4.4), (3.2, 9.0), (0.8, 9.0)]),
        ],
        "bug" | "virus" | "spider" => &[
            E(5.0, 5.6, 2.4, 3.4),
            L(&[(5.0, 2.2), (5.0, 9.0)]),
            L(&[(0.8, 3.4), (2.8, 4.4)]),
            L(&[(9.2, 3.4), (7.2, 4.4)]),
            L(&[(0.6, 6.4), (2.6, 6.4)]),
            L(&[(9.4, 6.4), (7.4, 6.4)]),
            L(&[(1.0, 9.2), (2.9, 7.8)]),
            L(&[(9.0, 9.2), (7.1, 7.8)]),
        ],
        "git" | "code-branch" | "code-fork" | "code-merge" | "branch" | "git-alt" => &[
            C(2.8, 1.8, 1.2, false),
            C(2.8, 8.2, 1.2, false),
            C(7.4, 3.6, 1.2, false),
            L(&[(2.8, 3.0), (2.8, 7.0)]),
            L(&[(7.4, 4.8), (7.4, 5.6), (2.8, 7.0)]),
        ],
        _ => return None,
    })
}

/// Whether the name has its own drawing (otherwise the neutral glyph).
pub(crate) fn known(name: &str) -> bool {
    parts(&base_name(name)).is_some()
}

/// The glyph for `name` drawn inside `rect` (square is best).
pub(crate) fn glyph(name: &str, rect: Rect) -> Vec<Part> {
    let side = rect.width().min(rect.height());
    let o = rect.center() - Vec2::splat(side / 2.0);
    let k = side / 10.0;
    let at = |x: f32, y: f32| pos2(o.x + x * k, o.y + y * k);
    let width = (side / 11.0).clamp(0.8, 4.0);
    let base = base_name(name);
    let list: &[P] = parts(&base).unwrap_or(&[
        // Neutral: a rounded tile with a small diamond.
        O(&[
            (2.0, 0.8),
            (8.0, 0.8),
            (9.2, 2.0),
            (9.2, 8.0),
            (8.0, 9.2),
            (2.0, 9.2),
            (0.8, 8.0),
            (0.8, 2.0),
        ]),
        F(&[(5.0, 2.8), (7.2, 5.0), (5.0, 7.2), (2.8, 5.0)]),
    ]);
    let mut out = Vec::with_capacity(list.len());
    for p in list {
        let part = match p {
            C(x, y, r, fill) => Part {
                kind: ShapeKind::Ellipse {
                    center: at(*x, *y),
                    radius: Vec2::splat(r * k),
                },
                fill: *fill,
                width,
            },
            E(x, y, rx, ry) => Part {
                kind: ShapeKind::Ellipse {
                    center: at(*x, *y),
                    radius: Vec2::new(rx * k, ry * k),
                },
                fill: false,
                width,
            },
            F(points) => Part {
                kind: ShapeKind::Polygon(points.iter().map(|&(x, y)| at(x, y)).collect()),
                fill: true,
                width,
            },
            O(points) => Part {
                kind: ShapeKind::Polygon(points.iter().map(|&(x, y)| at(x, y)).collect()),
                fill: false,
                width,
            },
            L(points) => Part {
                kind: ShapeKind::Polyline(points.iter().map(|&(x, y)| at(x, y)).collect()),
                fill: false,
                width,
            },
            A(x, y, r, a0, a1) => {
                let steps = (((a1 - a0).abs() / 12.0).ceil() as usize).clamp(3, 40);
                let pts: Vec<Pos2> = (0..=steps)
                    .map(|i| {
                        let a = (a0 + (a1 - a0) * i as f32 / steps as f32) * PI / 180.0;
                        at(x + r * a.cos(), y + r * a.sin())
                    })
                    .collect();
                Part {
                    kind: ShapeKind::Polyline(pts),
                    fill: false,
                    width,
                }
            }
        };
        out.push(part);
    }
    out
}
