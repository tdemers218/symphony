//! The menu bar as data: where every command lives (docs/DESIGN.md §3.4).
//!
//! The top menus are drawn from [`BAR`], and Search reads the same table to
//! show where a result lives (D3.23), so the two can't drift apart. A test
//! checks that every action has exactly one home (D3.17).

use crate::keymap::Action;
use crate::views::timing::TimelineAction as T;

/// One line of a menu.
#[derive(Clone, Copy, Debug)]
pub enum Item {
    /// Run an action, showing its shortcut, and its tick if it's a setting.
    Do(Action),
    /// Something the app draws itself (a dialog, a list, a number).
    Special(Special),
    Sep,
    /// A submenu: one level only (D3.21).
    Sub(&'static str, &'static [Item]),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Special {
    ExportGif,
    ExportPng,
    ExportMovie,
    TimeLapse,
    Quit,
    Preferences,
    /// Insert: one submenu per Node Library group, in the library's order.
    NodeGroups,
    /// Insert: installed node group extras.
    ExtraGroups,
    /// Scene: how many frames to insert, then insert them.
    InsertFrames,
    /// Scene: how many frames to remove from the playhead, then remove them.
    RemoveFrames,
    /// Scene: the frame rate, as a submenu of rates.
    FrameRate,
    /// Scene: how many frames the scene has.
    SceneLength,
    /// Windows: every view.
    Views,
    Manual,
    Shortcuts,
    Licences,
    /// Debug builds only.
    IconSheet,
    Update,
    Version,
}

use Item::{Do, Sep, Special as Sp, Sub};

/// The menu bar, in order (D3.16). Each menu holds one subject (D3.18).
pub const BAR: &[(&str, &[Item])] = &[
    (
        "File",
        &[
            Do(Action::NewScene),
            Do(Action::Open),
            Do(Action::PreviousVersion),
            Sep,
            Do(Action::Save),
            Do(Action::SaveAs),
            Sep,
            Do(Action::Import),
            Sub(
                "Export",
                &[
                    Sp(Special::ExportGif),
                    Sp(Special::ExportPng),
                    Sp(Special::ExportMovie),
                ],
            ),
            Sp(Special::TimeLapse),
            Sep,
            Sp(Special::Quit),
        ],
    ),
    (
        "Edit",
        &[
            Do(Action::Undo),
            Do(Action::Redo),
            Sep,
            Do(Action::Cut),
            Do(Action::Copy),
            Do(Action::Paste),
            Do(Action::Delete),
            Sep,
            Do(Action::SelectAll),
            Do(Action::DeselectAll),
            Sep,
            Sub(
                "Group",
                &[
                    Do(Action::GroupNodes),
                    Do(Action::UngroupNodes),
                    Sep,
                    Do(Action::EnterGroup),
                    Do(Action::ExitGroup),
                ],
            ),
            Do(Action::ArrangeNodes),
            Sep,
            Do(Action::ToggleLayerVisible),
            Do(Action::Timeline(T::DeleteLayer)),
            Sep,
            Sp(Special::Preferences),
        ],
    ),
    (
        "View",
        &[
            Sub(
                "Onion Skin",
                &[
                    Do(Action::ToggleOnionSkin),
                    Sep,
                    Do(Action::OnionMorePrevious),
                    Do(Action::OnionLessPrevious),
                    Do(Action::OnionMoreNext),
                    Do(Action::OnionLessNext),
                    Sep,
                    Do(Action::OnionNoPrevious),
                    Do(Action::OnionPrevious1),
                    Do(Action::OnionPrevious2),
                    Do(Action::OnionPrevious3),
                    Sep,
                    Do(Action::OnionNoNext),
                    Do(Action::OnionNext1),
                    Do(Action::OnionNext2),
                    Do(Action::OnionNext3),
                ],
            ),
            Sub(
                "Show",
                &[
                    Do(Action::ShowStrokes),
                    Do(Action::ToggleSelectedPoints),
                    Do(Action::PreviewArtLayers),
                    Do(Action::ToggleCameraEffects),
                    Do(Action::ChartsVisible),
                    Do(Action::RenderNodePreview),
                ],
            ),
            Sep,
            Do(Action::ZoomIn),
            Do(Action::ZoomOut),
            Do(Action::RotateCw),
            Do(Action::RotateCcw),
            Sep,
            Do(Action::ResetZoom),
            Do(Action::ResetRotation),
            Do(Action::ResetPan),
            Do(Action::ResetView),
            Do(Action::ResetNodeView),
            Sep,
            Do(Action::MirrorView),
        ],
    ),
    (
        "Play",
        &[
            Do(Action::PlayPause),
            Sep,
            Do(Action::FirstFrame),
            Do(Action::PrevFrame),
            Do(Action::NextFrame),
            Do(Action::LastFrame),
            Sep,
            Do(Action::SetPlayStart),
            Do(Action::SetPlayEnd),
            Do(Action::ClearPlayRange),
            Do(Action::ToggleLoop),
        ],
    ),
    (
        "Insert",
        &[
            Do(Action::AddLayer),
            Sep,
            Sp(Special::NodeGroups),
            Sep,
            Sp(Special::ExtraGroups),
        ],
    ),
    (
        "Scene",
        &[
            Do(Action::Timeline(T::InsertInbetween)),
            Sp(Special::InsertFrames),
            Do(Action::Timeline(T::RemoveFrame)),
            Sp(Special::RemoveFrames),
            Sep,
            Sp(Special::SceneLength),
            Sp(Special::FrameRate),
        ],
    ),
    (
        "Drawing",
        &[
            Sub(
                "Tools",
                &[
                    // The Tools toolbar's default order: the most used first.
                    Do(Action::ToolBrush),
                    Do(Action::ToolPencil),
                    Do(Action::ToolEraser),
                    Do(Action::ToolSelect),
                    Do(Action::SelectCutter),
                    Do(Action::ToolTransform),
                    Do(Action::ToolPaint),
                    Do(Action::ToolPaintUnpainted),
                    Do(Action::ToolRepaint),
                    Do(Action::ToolUnpaint),
                    Do(Action::ToolLine),
                    Do(Action::ToolDropper),
                    Do(Action::ToolLineEditor),
                    Do(Action::ToolCloseGap),
                    Do(Action::ToolText),
                    Do(Action::ToolGuides),
                    Do(Action::ToolHand),
                    Do(Action::ToolZoom),
                    Sep,
                    Do(Action::IncreaseBrushSize),
                    Do(Action::DecreaseBrushSize),
                ],
            ),
            Do(Action::ColourPicker),
            Sep,
            Do(Action::CreateEmptyDrawing),
            Do(Action::Timeline(T::InsertNew)),
            Do(Action::Timeline(T::Duplicate)),
            Do(Action::Timeline(T::CloneDrawing)),
            Do(Action::Timeline(T::CopyDrawing)),
            Do(Action::Timeline(T::PasteDrawing)),
            Sep,
            Do(Action::SubstitutePrevious),
            Do(Action::SubstituteNext),
            Do(Action::GoToPreviousDrawing),
            Do(Action::GoToNextDrawing),
            Sep,
            Sub(
                "Art Layers",
                &[
                    Do(Action::SwitchLineColourArt),
                    Do(Action::SwitchOverlayUnderlay),
                    Do(Action::CreateColourArt),
                ],
            ),
            Sub(
                "Transform",
                &[Do(Action::FlipHorizontal), Do(Action::FlipVertical)],
            ),
            Sub("Colour Protection", &[Do(Action::RespectProtectedColours)]),
        ],
    ),
    (
        "Animation",
        &[
            Do(Action::ToggleAutoKey),
            Sep,
            Do(Action::Timeline(T::SetKey)),
            Do(Action::Timeline(T::DeleteKey)),
            Sep,
            Do(Action::IncreaseExposure),
            Do(Action::DecreaseExposure),
            Sep,
            Sub(
                "Smart Chart",
                &[
                    Do(Action::ChartRole),
                    Do(Action::ChartHold),
                    Do(Action::ChartPose),
                    Do(Action::ChartEvenSpacing),
                    Sep,
                    Do(Action::ChartEarlier),
                    Do(Action::ChartLater),
                    Sep,
                    Do(Action::ChartUnfollow),
                ],
            ),
        ],
    ),
    (
        "Windows",
        &[Sp(Special::Views), Sep, Do(Action::MaximiseView)],
    ),
    (
        "Help",
        &[
            Do(Action::Search),
            Sp(Special::Manual),
            Sp(Special::Shortcuts),
            Sep,
            Sp(Special::Licences),
            Sp(Special::IconSheet),
            Sep,
            Sp(Special::Update),
            Sp(Special::Version),
        ],
    ),
];

/// The words a menu shows for `action`. An item that opens a dialog ends
/// with one ellipsis character (D3.21).
pub fn label(action: Action) -> String {
    match action {
        Action::Open | Action::PreviousVersion | Action::SaveAs => format!("{}…", action.name()),
        _ => action.name().to_owned(),
    }
}

/// Where `action` lives, such as "Edit → Group" (D3.23).
pub fn path(action: Action) -> Option<String> {
    fn find(items: &[Item], action: Action) -> Option<Option<&'static str>> {
        items.iter().find_map(|item| match *item {
            Do(a) if a == action => Some(None),
            Sub(title, inner) => find(inner, action).map(|_| Some(title)),
            _ => None,
        })
    }
    BAR.iter().find_map(|(menu, items)| {
        find(items, action).map(|sub| match sub {
            Some(sub) => format!("{menu} → {sub}"),
            None => (*menu).to_owned(),
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Actions with no menu line of their own, and why.
    const NOT_IN_MENUS: &[Action] = &[
        // Windows → Node Properties opens the same view.
        Action::ShowNodeProperties,
    ];

    fn actions(items: &[Item], out: &mut Vec<Action>) {
        for item in items {
            match *item {
                Do(a) => out.push(a),
                Sub(_, inner) => actions(inner, out),
                _ => {}
            }
        }
    }

    fn all_menu_actions() -> Vec<Action> {
        let mut out = Vec::new();
        for (_, items) in BAR {
            actions(items, &mut out);
        }
        out
    }

    #[test]
    fn every_action_has_a_home_in_the_menus() {
        let placed = all_menu_actions();
        let missing: Vec<_> = Action::ALL
            .iter()
            .filter(|a| !placed.contains(a) && !NOT_IN_MENUS.contains(a))
            .collect();
        assert!(missing.is_empty(), "no menu home (D8.7): {missing:?}");
    }

    #[test]
    fn no_action_has_two_homes() {
        let placed = all_menu_actions();
        let twice: Vec<_> = placed
            .iter()
            .enumerate()
            .filter(|(i, a)| placed[..*i].contains(a))
            .map(|(_, a)| a)
            .collect();
        assert!(twice.is_empty(), "more than one home (D3.17): {twice:?}");
    }

    #[test]
    fn the_menu_bar_has_the_designed_order() {
        let names: Vec<_> = BAR.iter().map(|(name, _)| *name).collect();
        assert_eq!(
            names,
            [
                "File",
                "Edit",
                "View",
                "Play",
                "Insert",
                "Scene",
                "Drawing",
                "Animation",
                "Windows",
                "Help"
            ]
        );
    }

    #[test]
    fn path_names_the_submenu() {
        assert_eq!(path(Action::GroupNodes).as_deref(), Some("Edit → Group"));
        assert_eq!(path(Action::Save).as_deref(), Some("File"));
        assert_eq!(
            path(Action::FlipHorizontal).as_deref(),
            Some("Drawing → Transform")
        );
    }

    #[test]
    fn dialog_items_end_with_one_ellipsis() {
        for a in [Action::Open, Action::SaveAs, Action::Import] {
            let text = label(a);
            assert!(text.ends_with('…') && !text.contains("..."), "{text}");
        }
    }
}
