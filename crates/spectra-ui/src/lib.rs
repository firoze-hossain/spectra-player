//! # Spectra UI Engine
//!
//! Hardware-agnostic modern acrylic UI, software rasterizer, real-time audio visualizers,
//! video scaler, effects studio, and interactive VLC-grade transport controls.

pub mod components;
pub mod draw;
pub mod font;
pub mod geom;
pub mod player;
pub mod scaler;

pub use draw::{draw_circle, draw_line, draw_rect_outline, fill_rect, fill_rounded_rect};
pub use font::{draw_char, draw_text, measure_text};
pub use geom::{Color, Rect};
pub use player::{SpectraPlayerView, UiCommand};
pub type NovaPlayerView = SpectraPlayerView;
pub use scaler::{blit_video_frame, compute_viewport_rect, compute_viewport_rect_zoom};

#[cfg(test)]
mod tests {
    use super::*;
    use spectra_core::types::AspectRatio;

    #[test]
    fn test_viewport_aspect_ratio_computation() {
        let vp = compute_viewport_rect(1024, 768, AspectRatio::Ratio16_9, 1920, 1080);
        assert_eq!(vp.w, 1024);
        assert_eq!(vp.h, 576);
        assert_eq!(vp.x, 0);
        assert_eq!(vp.y, (768 - 576) / 2);

        let vp2 = compute_viewport_rect(1920, 800, AspectRatio::Ratio16_9, 1920, 1080);
        assert_eq!(vp2.h, 800);
        assert_eq!(vp2.w, (800.0 * 16.0 / 9.0) as i32);
    }

    #[test]
    fn test_player_view_render_and_click_dispatch() {
        let mut view = SpectraPlayerView::new();
        let mut surface = vec![0u32; 1024 * 720];

        view.render(&mut surface, 1024, 720);
        assert!(surface.iter().any(|&p| p != 0));
        assert_eq!(view.engine.state, spectra_core::types::PlaybackState::Stopped);

        // Standby "Open File" stage button should request native file dialog
        let open_btn = view.idle_areas.as_ref().unwrap().open_file_btn;
        assert!(view.handle_click(open_btn.x + 8, open_btn.y + 8, 1024, 720));
        assert_eq!(view.take_commands(), vec![UiCommand::OpenFileDialog]);

        // After loading media, Play/Pause toggles cleanly
        let mp4_bytes = [
            0x00, 0x00, 0x00, 0x14, b'f', b't', b'y', b'p', b'i', b's', b'o', b'm',
            0x00, 0x00, 0x02, 0x00, b'm', b'p', b'4', b'1',
        ];
        view.engine.load_file("clip.mp4", &mp4_bytes);
        view.render(&mut surface, 1024, 720);
        assert_eq!(view.engine.state, spectra_core::types::PlaybackState::Playing);

        let play_btn = view.bottom_areas.unwrap().play_pause_btn;
        let clicked = view.handle_click(play_btn.x + 5, play_btn.y + 5, 1024, 720);
        assert!(clicked);
        assert_eq!(view.engine.state, spectra_core::types::PlaybackState::Paused);

        view.handle_click(play_btn.x + 5, play_btn.y + 5, 1024, 720);
        assert_eq!(view.engine.state, spectra_core::types::PlaybackState::Playing);
    }

    #[test]
    fn test_playlist_and_info_overlay_toggles() {
        let mut view = SpectraPlayerView::new();
        let mut surface = vec![0u32; 800 * 600];

        view.render(&mut surface, 800, 600);

        let pl_btn = view.top_areas.unwrap().playlist_btn;
        view.handle_click(pl_btn.x + 4, pl_btn.y + 4, 800, 600);
        assert!(view.show_playlist);

        let info_btn = view.top_areas.unwrap().info_btn;
        view.handle_click(info_btn.x + 4, info_btn.y + 4, 800, 600);
        assert!(view.show_info);
    }

    #[test]
    fn test_menubar_and_vlc_dropdown_menus() {
        let mut view = SpectraPlayerView::new();
        let mut surface = vec![0u32; 1024 * 720];

        view.render(&mut surface, 1024, 720);

        // 1. Click "Media" (Menu 0)
        view.handle_click(12, 10, 1024, 720);
        assert_eq!(view.menubar_state.active_menu, Some(0));

        // 2. Hover over "Playback" (Menu 1)
        view.handle_mouse_move(65, 10, false, 1024, 720);
        assert_eq!(view.menubar_state.active_menu, Some(1));

        // 3. Click "Audio" menu title (Menu 2)
        view.handle_click(130, 10, 1024, 720);
        assert_eq!(view.menubar_state.active_menu, Some(2));

        // 4. Click "Help" menu title (Menu 7)
        let help_rect = components::menu_bar::MenuBarLayout::new(1024).menu_rects[7];
        view.handle_click(help_rect.x + 5, help_rect.y + 5, 1024, 720);
        assert_eq!(view.menubar_state.active_menu, Some(7));

        // 5. Click "About Spectra..." (index 2 in Help menu: Check for Updates, separator, About Spectra...)
        let menu_x = help_rect.x.min(1024 - 256);
        let item_h = 22;
        let about_y = 24 + 4 + 2 * item_h + 10;
        view.handle_click(menu_x + 20, about_y, 1024, 720);
        assert!(view.show_about, "Clicking About Spectra should open modal dialog");
        assert_eq!(view.menubar_state.active_menu, None);

        // 6. Close About dialog
        view.render(&mut surface, 1024, 720);
        let close_btn = view.about_close_btn.unwrap();
        view.handle_click(close_btn.x + 5, close_btn.y + 5, 1024, 720);
        assert!(!view.show_about);

        // 7. Bottom bar VLC controls: Stop, Loop, Shuffle, Fullscreen, Effects
        let btm = view.bottom_areas.unwrap();
        view.handle_click(btm.stop_btn.x + 5, btm.stop_btn.y + 5, 1024, 720);
        assert_eq!(view.engine.state, spectra_core::types::PlaybackState::Stopped);

        view.handle_click(btm.loop_btn.x + 5, btm.loop_btn.y + 5, 1024, 720);
        assert!(view.is_looping);

        view.handle_click(btm.shuffle_btn.x + 5, btm.shuffle_btn.y + 5, 1024, 720);
        assert!(view.is_shuffling);

        view.handle_click(btm.fullscreen_btn.x + 5, btm.fullscreen_btn.y + 5, 1024, 720);
        assert!(view.is_fullscreen);

        view.handle_click(btm.effects_eq_btn.x + 5, btm.effects_eq_btn.y + 5, 1024, 720);
        assert!(view.show_effects);
    }

    #[test]
    fn test_mobile_portrait_and_landscape_no_overflow_or_overlap() {
        for (w, h) in [(360usize, 780usize), (412, 915), (840, 380)] {
            let mut view = SpectraPlayerView::new();
            let mut surface = vec![0u32; w * h];
            view.render(&mut surface, w, h);

            // All 8 menu bar items (including "Help") must fit cleanly inside screen width
            let menu_layout = components::menu_bar::MenuBarLayout::new(w as i32);
            assert!(
                menu_layout.menu_rects[7].right() <= w as i32,
                "Help menu clipped at {w}x{h}: {:?}",
                menu_layout.menu_rects[7]
            );

            // Standby buttons must fit completely inside screen bounds
            let idle = view.idle_areas.as_ref().unwrap();
            for btn in [idle.open_file_btn, idle.open_folder_btn, idle.open_stream_btn] {
                assert!(btn.x >= 0, "button x<0 at {w}x{h}: {btn:?}");
                assert!(btn.right() <= w as i32, "button overflows right at {w}x{h}: {btn:?}");
                assert!(btn.y >= 0 && btn.bottom() <= h as i32, "button overflows y at {w}x{h}: {btn:?}");
            }

            // Visible bottom bar buttons must fit inside bar and never overlap each other
            let btm = view.bottom_areas.unwrap();
            let visible: Vec<Rect> = [
                btm.play_pause_btn,
                btm.stop_btn,
                btm.prev_btn,
                btm.next_btn,
                btm.fullscreen_btn,
                btm.effects_eq_btn,
                btm.playlist_btn,
                btm.loop_btn,
                btm.shuffle_btn,
                btm.step_back_btn,
                btm.step_fwd_btn,
                btm.volume_mute_btn,
                btm.volume_slider,
                btm.speed_btn,
                btm.aspect_btn,
                btm.cc_btn,
                btm.snap_btn,
            ]
            .into_iter()
            .filter(|r| r.w > 0 && r.h > 0)
            .collect();

            for (i, a) in visible.iter().enumerate() {
                assert!(a.x >= btm.bar_rect.x && a.right() <= btm.bar_rect.right(), "btn overflows bar at {w}x{h}: {a:?}");
                for b in visible.iter().skip(i + 1) {
                    let overlaps = a.x < b.right() && a.right() > b.x && a.y < b.bottom() && a.bottom() > b.y;
                    assert!(!overlaps, "buttons overlap at {w}x{h}: {a:?} vs {b:?}");
                }
            }
        }
    }
}
