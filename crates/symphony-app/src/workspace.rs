//! Views and workspaces. A workspace is a saved docking layout. Like
//! Harmony, layout changes auto-save into the active workspace, and Reset
//! puts it back to its preset.
//!
//! Presets follow the workspaces Harmony ships (Default, Hand-Drawn
//! Animation, Compositing). The exact view placement is our own
//! approximation and still needs checking against Harmony 27.

use egui_dock::{DockState, NodeIndex};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum View {
    Camera,
    Drawing,
    Timeline,
    Xsheet,
    Node,
    ToolProperties,
    Colour,
    LayerProperties,
    Function,
    Library,
    NodeLibrary,
    Multiplane,
    UndoHistory,
    Manual,
    ColourLab,
    Reference,
}

impl View {
    pub const ALL: [View; 16] = [
        View::Camera,
        View::Drawing,
        View::Timeline,
        View::Xsheet,
        View::Node,
        View::ToolProperties,
        View::Colour,
        View::LayerProperties,
        View::Function,
        View::Library,
        View::NodeLibrary,
        View::Multiplane,
        View::UndoHistory,
        View::Manual,
        View::ColourLab,
        View::Reference,
    ];

    pub fn title(self) -> &'static str {
        match self {
            View::Camera => "Camera",
            View::Drawing => "Drawing",
            View::Timeline => "Timeline",
            View::Xsheet => "Xsheet",
            View::Node => "Node",
            View::Multiplane => "3D View",
            View::ToolProperties => "Tool Properties",
            View::Colour => "Colour",
            View::LayerProperties => "Node Properties",
            View::Function => "Function",
            View::NodeLibrary => "Node Library",
            View::Library => "Library",
            View::UndoHistory => "Undo History",
            View::Manual => "Manual",
            View::ColourLab => "Colour Lab",
            View::Reference => "Reference Board",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Workspace {
    Default,
    HandDrawn,
    Compositing,
    Rough,
    Clean,
    Colour,
    Drawing,
}

impl Workspace {
    pub const ALL: [Workspace; 7] = [
        Workspace::Default,
        Workspace::HandDrawn,
        Workspace::Compositing,
        Workspace::Rough,
        Workspace::Clean,
        Workspace::Colour,
        Workspace::Drawing,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Workspace::Default => "Default",
            Workspace::HandDrawn => "Hand-Drawn Animation",
            Workspace::Compositing => "Compositing",
            Workspace::Rough => "Rough",
            Workspace::Clean => "Clean",
            Workspace::Colour => "Colour",
            Workspace::Drawing => "Drawing",
        }
    }

    pub const PRODUCTION_LAYOUTS: [Self; 4] =
        [Self::Rough, Self::Clean, Self::Colour, Self::Drawing];

    pub fn allows_view(self, view: View) -> bool {
        self != Self::Drawing || !matches!(view, View::Timeline | View::Xsheet | View::Function)
    }

    pub fn allows_action(self, action: crate::keymap::Action) -> bool {
        use crate::keymap::Action::*;
        self != Self::Drawing
            || !matches!(
                action,
                PrevFrame
                    | NextFrame
                    | FirstFrame
                    | LastFrame
                    | PlayPause
                    | IncreaseExposure
                    | DecreaseExposure
                    | SetPlayStart
                    | SetPlayEnd
                    | ClearPlayRange
                    | ToggleLoop
                    | SubstituteNext
                    | SubstitutePrevious
                    | GoToNextDrawing
                    | GoToPreviousDrawing
                    | ToggleAutoKey
                    | ChartRole
                    | ChartHold
                    | ChartEarlier
                    | ChartLater
                    | ChartPose
                    | ChartEvenSpacing
                    | ChartUnfollow
                    | ChartsVisible
                    | ToggleOnionSkin
                    | OnionMorePrevious
                    | OnionLessPrevious
                    | OnionMoreNext
                    | OnionLessNext
                    | OnionPrevious1
                    | OnionPrevious2
                    | OnionPrevious3
                    | OnionNoPrevious
                    | OnionNext1
                    | OnionNext2
                    | OnionNext3
                    | OnionNoNext
            ) && !matches!(action, Timeline(a) if a != crate::views::timing::TimelineAction::DeleteLayer)
    }

    pub fn preferred_art(self) -> Option<symphony_core::stroke::ArtLayer> {
        use symphony_core::stroke::ArtLayer;
        match self {
            Self::Rough => Some(ArtLayer::Sketch),
            Self::Clean => Some(ArtLayer::LineArt),
            Self::Colour => Some(ArtLayer::ColourArt),
            _ => None,
        }
    }

    pub fn preset(self) -> DockState<View> {
        use View::*;
        match self {
            Workspace::Default => {
                let mut d = DockState::new(vec![Camera, Drawing, Node]);
                let s = d.main_surface_mut();
                let [main, right] = s.split_right(
                    NodeIndex::root(),
                    0.78,
                    vec![ToolProperties, LayerProperties],
                );
                let [_tools, _colour] = s.split_below(right, 0.5, vec![Colour]);
                let [_cam, _bottom] = s.split_below(main, 0.68, vec![Timeline, Xsheet, Function]);
                d
            }
            Workspace::HandDrawn => {
                let mut d = DockState::new(vec![Camera, Drawing]);
                let s = d.main_surface_mut();
                let [main, _xsheet] = s.split_right(NodeIndex::root(), 0.72, vec![Xsheet]);
                let [left, _cam] = s.split_left(main, 0.24, vec![ToolProperties]);
                let [_tools, _colour] = s.split_below(left, 0.5, vec![Colour]);
                d
            }
            Workspace::Compositing => {
                let mut d = DockState::new(vec![Node, Multiplane]);
                let s = d.main_surface_mut();
                let [node, cam] = s.split_right(NodeIndex::root(), 0.5, vec![Camera]);
                let [_node, _bottom] = s.split_below(node, 0.65, vec![LayerProperties, Library]);
                let [_, _timeline] = s.split_below(cam, 0.65, vec![Timeline]);
                d
            }
            Workspace::Rough | Workspace::Clean | Workspace::Colour | Workspace::Drawing => {
                let single = self == Workspace::Drawing;
                let mut d = DockState::new(if single {
                    vec![Drawing]
                } else {
                    vec![Drawing, Camera]
                });
                let s = d.main_surface_mut();
                let (upper, lower) = if self == Workspace::Colour {
                    (Colour, ToolProperties)
                } else {
                    (ToolProperties, Colour)
                };
                let [main, right] = s.split_right(NodeIndex::root(), 0.76, vec![upper]);
                s.split_below(right, 0.58, vec![lower]);
                if !single {
                    s.split_below(main, 0.74, vec![Timeline]);
                }
                d
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drawing_workspace_gates_timing_without_gating_drawing_commands() {
        use crate::{keymap::Action, search::Command};
        for command in [
            Command::GoToFrame(12),
            Command::InsertInbetweens(2),
            Command::Action(Action::PlayPause),
            Command::ShowView(View::Timeline),
        ] {
            assert!(!command.available_in(Workspace::Drawing));
            assert!(command.available_in(Workspace::Rough));
        }
        assert!(Command::Action(Action::ToolBrush).available_in(Workspace::Drawing));
        assert!(Command::ShowView(View::Colour).available_in(Workspace::Drawing));
    }

    #[test]
    fn production_presets_keep_timing_in_shot_workspaces() {
        for workspace in Workspace::PRODUCTION_LAYOUTS {
            let layout = workspace.preset();
            assert!(layout.find_tab(&View::Drawing).is_some());
            assert_eq!(
                layout.find_tab(&View::Timeline).is_some(),
                workspace != Workspace::Drawing
            );
            assert!(layout.find_tab(&View::Xsheet).is_none());
        }
    }
}
