use super::*;
use crate::model::{TimeSignature, TrackRole};

fn project() -> Project {
    Project::new(Track::new(1, "a", TrackRole::Guitar), 10.0, 120.0, TimeSignature::COMMON)
}

#[test]
fn out_of_range_values_are_clamped() {
    let mut ui = UiState { focus_strength: 7.0, spectro_q: 1e9, spectro_black: 0.6, spectro_white: 0.6, speed: 9.0, synth_volume: -1.0, ..UiState::default() };
    ui.snap_grid.divisions = vec![5, 4, 4, 3];
    (ui.view.scroll_y, ui.view.pitch, ui.view.pixels_per_sec) = (f64::NAN, Some((9.0, 3.0)), 0.0);
    ui.sanitise();
    assert_eq!((ui.focus_strength, ui.spectro_q, ui.speed, ui.synth_volume), (1.0, 120.0, 1.5, 0.0));
    assert!(ui.spectro_white - ui.spectro_black >= LEVELS_MIN_GAP - 1e-6 && ui.spectro_black == 0.6);
    assert_eq!(ui.snap_grid.divisions, [4, 3]);
    assert_eq!(ui.view, ViewState::default());
    assert_eq!(clamp_levels(-3.0, f32::NAN), (0.0, 1.0));
}

#[test]
fn a_stale_state_is_brought_in_line_with_the_project() {
    let p = project();
    let end = TempoMap::new(&p.measures).grid_end_sec(p.measures.len() - 1);
    let mut ui = UiState { playhead_sec: 1e6, selected_region: Some((-2.0, 1e6)), reference_track: Some(7), lane_rows: vec![(1, 3), (7, 4)], ..UiState::default() };
    ui.view.scroll_sec = 1e6;
    ui.tracks = vec![TrackMix { id: 7, muted: true, ..Default::default() }, TrackMix { id: 1, volume: 9.0, solo: true, ..Default::default() }];
    ui.fit_to(&p);
    assert_eq!((ui.playhead_sec, ui.view.scroll_sec, ui.selected_region), (end, end, Some((0.0, end))));
    assert_eq!((ui.reference_track, ui.lane_rows.as_slice()), (None, &[(1, 3)][..]));
    assert_eq!(ui.tracks.len(), 1);
    let mut mixed = p.clone();
    ui.apply_mix(&mut mixed);
    assert!(mixed.tracks[0].solo && mixed.tracks[0].volume == Track::MAX_VOLUME);
    let mut captured = UiState::default();
    captured.capture_mix(&mixed);
    assert_eq!(captured.tracks, ui.tracks.iter().map(|t| TrackMix { volume: Track::MAX_VOLUME, ..*t }).collect::<Vec<_>>());
}
