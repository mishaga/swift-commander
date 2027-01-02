use std::path::Path;

use super::*;
use crate::sorting::Sorting;
use crate::test_support::{TempDir, visible};

#[test]
fn borders_survive_any_width() {
    for width in 1..40 {
        let top = border_top("/some/long/path/to/show", width);
        assert_eq!(text::width(&top), width + 2);
        let field = TextField::new("query");
        for alert in [true, false] {
            let bar = input_border(" Search: ", &field, width, alert);
            assert_eq!(text::width(&visible(&bar)), width + 2);
        }
    }
}

#[test]
fn bottom_border_shows_what_fits() {
    let labels = ["3 selected: 1.2 MB".to_string(), "3 selected".to_string()];
    let free = Some(5 << 30);
    for width in 1..60 {
        for labels in [&labels[..], &[]] {
            for free in [free, None] {
                let border = border_bottom(labels, free, width);
                assert_eq!(text::width(&border), width + 2);
            }
        }
    }
    for (width, border) in [
        (40, "└─ 3 selected: 1.2 MB ───── 5.0 GB free ─┘"),
        (30, "└─ 3 selected: 1.2 MB ─────────┘"),
        (20, "└─ 3 selected ───────┘"),
        (10, "└──────────┘"),
    ] {
        assert_eq!(border_bottom(&labels, free, width), border);
    }
    assert_eq!(border_bottom(&[], free, 20), "└────── 5.0 GB free ─┘");
}

#[test]
fn size_is_never_cut() {
    let file = |size| FileItem {
        size,
        ..FileItem::in_archive("a")
    };
    for (bytes, human, shown) in [
        (None, false, "?"),
        (Some(1_500_000), false, "1500000"),
        (Some(1_500_000), true, "1.4M"),
        (Some(999_999_999_999), false, "999999999999"),
        (Some(1_500_000_000_001), false, "1.4T"),
    ] {
        assert_eq!(size_text(&file(bytes), human), shown);
    }
    assert!(size_text(&file(Some(u64::MAX)), false).len() <= MAX_SIZE_WIDTH);
    let directory = FileItem {
        is_dir: true,
        ..file(None)
    };
    assert_eq!(size_text(&directory, false), "-");
}

/// A panel of the directory `dir`, and the columns shown in it at `width`.
fn fitting(dir: &TempDir, width: usize) -> [bool; 6] {
    let panel = Panel::new(Path::new(&dir.path()), true, Sorting::default());
    let all = Columns {
        shown: ColumnSettings {
            created: true,
            modified: true,
            ..ColumnSettings::default()
        },
        human_sizes: true,
    };
    let mut shown = all.fitting(&panel, width).shown;
    shown.switches().map(|(_, is_shown)| *is_shown)
}

#[test]
fn columns_give_way_to_long_names() {
    let dir = TempDir::new();
    dir.file("a", "");
    let hidden = |shown: [bool; 6]| shown.iter().filter(|is_shown| !**is_shown).count();
    assert_eq!(hidden(fitting(&dir, 90)), 0); // a short name needs little
    dir.file("a name much longer than what it gets at least", "");
    assert_eq!(hidden(fitting(&dir, 200)), 0);
    // Permission, Owner, Group, Size, Created, Modified
    assert_eq!(fitting(&dir, 40), [false, false, false, true, false, false]);
    assert_eq!(hidden(fitting(&dir, 15)), 6);
    let counts: Vec<usize> = (1..120).map(|width| hidden(fitting(&dir, width))).collect();
    assert!(counts.is_sorted_by(|a, b| a >= b));
}
