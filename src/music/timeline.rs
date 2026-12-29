//! Position estimation and choosing which media session to show.

use super::MediaSnapshot;

/// A player that has not refreshed its timeline in this long is no longer
/// reporting a trustworthy position. Extrapolating a stale position by
/// wall-clock time can push the bar to the very end and show "-0:00" while
/// the song is still playing (NetEase Cloud Music does exactly this).
pub const STALE_TIMELINE_MS: u64 = 15_000;

pub fn timeline_stale(s: &MediaSnapshot, now_ms: u64) -> bool {
    s.playing && now_ms.saturating_sub(s.updated_at_ms) > STALE_TIMELINE_MS
}

/// Progress clock for players that report a position but stop refreshing
/// `LastUpdatedTime` (NetEase Cloud Music resets `Position` on a new track
/// without updating the timestamp). Once a stale timeline is seen, anchor to
/// that observed position and advance from the local clock instead of either
/// extrapolating across the whole stale gap or freezing at "--:--".
#[derive(Default)]
pub struct PositionClock {
    /// True while the local clock is following `anchor_pos` from `anchor_tick`.
    running: bool,
    anchor_pos: u64,
    anchor_tick: u64,
    /// The position last shown, kept while paused and across a collapse so
    /// reopening the panel does not rewind to 0:00.
    frozen: Option<u64>,
}

impl PositionClock {
    pub fn reset(&mut self) {
        self.running = false;
        self.anchor_pos = 0;
        self.anchor_tick = 0;
        self.frozen = None;
    }

    pub fn position(&mut self, s: &MediaSnapshot, now_ms: u64) -> u64 {
        // Paused: keep the time we reached; the player often drops Position
        // to 0 on pause, and collapsing the island must not rewind it either.
        if !s.playing {
            let at = if s.position_ms > 0 {
                s.position_ms
            } else if self.running {
                let mut p = self.anchor_pos.saturating_add(now_ms.saturating_sub(self.anchor_tick));
                if s.duration_ms > 0 {
                    p = p.min(s.duration_ms);
                }
                p
            } else {
                self.frozen.unwrap_or(0)
            };
            self.running = false;
            self.frozen = Some(at);
            return at;
        }
        // Some players (NetEase Cloud Music) keep Position at 0 while playing
        // and refresh LastUpdatedTime on every poll, so the timeline never
        // looks stale yet there is nothing to extrapolate from. Run those on
        // the local clock too instead of freezing at 0:00.
        let zero_while_playing = s.position_ms == 0 && s.duration_ms > 0;
        if !timeline_stale(s, now_ms) && !zero_while_playing {
            self.running = false;
            self.frozen = None;
            return estimate_position(s, now_ms);
        }
        // A new track (or a real seek back) resets the player's position.
        let moved = self.running && s.position_ms > 0 && s.position_ms.saturating_add(1_000) < self.anchor_pos;
        if !self.running || moved {
            // A zero-reporting player resumes from where it was frozen, so a
            // collapsed island does not start the song over at 0:00.
            self.anchor_pos = if zero_while_playing { self.frozen.unwrap_or(0) } else { s.position_ms };
            self.anchor_tick = now_ms;
            self.running = true;
        }
        let mut pos = self.anchor_pos.saturating_add(now_ms.saturating_sub(self.anchor_tick));
        if s.duration_ms > 0 {
            pos = pos.min(s.duration_ms);
        }
        self.frozen = Some(pos);
        pos
    }
}

/// One media session as seen by the picker.
#[derive(Clone, Debug, PartialEq)]
pub struct SessionState {
    pub id: String,
    pub playing: bool,
    /// When it last started playing or changed track (tick ms).
    pub last_active_ms: u64,
}

/// Where playback is at `now_ms`: frozen while paused, advancing by
/// elapsed time x rate while playing, never past the end or before the
/// last reported position.
pub fn estimate_position(s: &MediaSnapshot, now_ms: u64) -> u64 {
    let mut pos = s.position_ms;
    if s.playing && !timeline_stale(s, now_ms) && s.rate.is_finite() && s.rate > 0.0 {
        let elapsed = now_ms.saturating_sub(s.updated_at_ms) as f64;
        pos = pos.saturating_add((elapsed * s.rate) as u64);
    }
    if s.duration_ms > 0 { pos.min(s.duration_ms) } else { pos }
}

/// How far back a late position report may pull the shown time before it
/// counts as a real seek.
pub const BACK_JITTER_MS: u64 = 1_500;

/// The position to show: while playing, a small step back (a player's
/// report arriving late) is held until the estimate catches up, so the
/// time never ticks back and forth over a second; a real seek moves at once.
pub fn steady_position(last_shown: Option<u64>, estimate: u64, playing: bool) -> u64 {
    match last_shown {
        Some(p) if playing && estimate < p && p - estimate <= BACK_JITTER_MS => p,
        _ => estimate,
    }
}

/// Which session to show: a playing one (the most recently started), else
/// the one Windows calls current, else the most recently active.
pub fn pick_session(list: &[SessionState], current: Option<&str>) -> Option<usize> {
    let is_current = |s: &SessionState| current.is_some_and(|id| id.eq_ignore_ascii_case(&s.id));
    // Windows decides between paused players. During playback it only breaks ties.
    list.iter().enumerate().max_by_key(|(_, s)| {
        let active = is_current(s);
        (s.playing, !s.playing && active, s.last_active_ms, active)
    }).map(|(i, _)| i)
}

/// The session of the player the user chose (#27), when it has one: among
/// several of its own (browser tabs), the playing one, else the latest.
pub fn prefer(list: &[SessionState], player: &str) -> Option<usize> {
    if player.is_empty() {
        return None;
    }
    list.iter()
        .enumerate()
        .filter(|(_, s)| s.id.eq_ignore_ascii_case(player))
        .max_by_key(|(_, s)| (s.playing, s.last_active_ms))
        .map(|(i, _)| i)
}

/// How many times to look again for art that a player sends late.
pub const ART_RETRIES: u8 = 4;

/// Whether to read the track again for album art: browsers often send the
/// title first and the thumbnail a moment later, without another event (and
/// until then still the last track's).
pub fn art_retry_due(tries: u8) -> bool {
    tries < ART_RETRIES
}

/// The picture to show once the thumbnail was `read` again: not the last
/// track's (`before`) until the last look (`settled`), and what is shown
/// (`current`) stays when nothing was read.
pub fn choose_art<T: PartialEq>(read: Option<T>, current: Option<T>, before: Option<&T>, settled: bool) -> Option<T> {
    match read {
        None => current,
        Some(a) if !settled && before == Some(&a) => current,
        Some(a) => Some(a),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(id: &str, playing: bool, last_active_ms: u64) -> SessionState {
        SessionState { id: id.into(), playing, last_active_ms }
    }

    #[test]
    fn the_chosen_player_is_shown_even_while_another_plays() {
        let list = [session("Chrome", true, 50), session("ytm.exe", false, 10), session("ytm.exe", false, 20)];
        assert_eq!(prefer(&list, "YTM.exe"), Some(2));
        assert_eq!(prefer(&list, ""), None);
        assert_eq!(prefer(&list, "Spotify.exe"), None, "not open: the usual rule picks");
        let both = [session("ytm.exe", false, 90), session("ytm.exe", true, 10)];
        assert_eq!(prefer(&both, "ytm.exe"), Some(1), "its playing session first");
    }

    #[test]
    fn art_is_looked_at_a_few_times_after_each_new_track() {
        assert!(art_retry_due(0));
        assert!(art_retry_due(ART_RETRIES - 1));
        assert!(!art_retry_due(ART_RETRIES));
    }

    #[test]
    fn the_last_tracks_picture_is_not_taken_for_the_new_ones() {
        let (old, new) = ("old", "new");
        // The browser still gives the old picture: none for now.
        assert_eq!(choose_art(Some(old), None, Some(&old), false), None);
        // Then the new one.
        assert_eq!(choose_art(Some(new), None, Some(&old), false), Some(new));
        // Still the same at the last look: the new track has the same picture.
        assert_eq!(choose_art(Some(old), None, Some(&old), true), Some(old));
        // Nothing read this time: what is shown stays.
        assert_eq!(choose_art(None, Some(new), Some(&old), false), Some(new));
        assert_eq!(choose_art(Some(new), None, None, false), Some(new));
    }

    fn snap(playing: bool, pos: u64, dur: u64, at: u64, rate: f64) -> MediaSnapshot {
        MediaSnapshot { playing, position_ms: pos, duration_ms: dur, updated_at_ms: at, rate, ..Default::default() }
    }

    #[test]
    fn small_late_corrections_never_tick_the_time_backwards() {
        // A report arriving late pulls the estimate back 300 ms: hold.
        assert_eq!(steady_position(Some(69_100), 68_800, true), 69_100);
        // Caught up again: follow the estimate.
        assert_eq!(steady_position(Some(69_100), 69_400, true), 69_400);
        // A real seek back moves at once.
        assert_eq!(steady_position(Some(69_100), 30_000, true), 30_000);
        // Paused, or nothing shown yet: the estimate as is.
        assert_eq!(steady_position(Some(69_100), 68_800, false), 68_800);
        assert_eq!(steady_position(None, 68_800, true), 68_800);
    }

    #[test]
    fn paused_position_does_not_advance() {
        assert_eq!(estimate_position(&snap(false, 30_000, 200_000, 1_000, 1.0), 61_000), 30_000);
    }

    #[test]
    fn playing_advances_by_elapsed_times_rate() {
        assert_eq!(estimate_position(&snap(true, 30_000, 200_000, 1_000, 1.0), 11_000), 40_000);
        assert_eq!(estimate_position(&snap(true, 30_000, 200_000, 1_000, 2.0), 11_000), 50_000);
    }

    #[test]
    fn position_clamps_to_duration() {
        assert_eq!(estimate_position(&snap(true, 190_000, 200_000, 0, 1.0), 10_000), 200_000);
    }

    #[test]
    fn a_stale_timeline_is_not_extrapolated_to_the_end() {
        // A player reporting 29 s of a 4:09 track and then going silent for
        // 40 minutes must not show the bar full and "-0:00".
        let s = snap(true, 29_255, 249_915, 62_084_996, 1.0);
        assert!(timeline_stale(&s, 64_474_078));
        assert_eq!(estimate_position(&s, 64_474_078), 29_255);
        assert!(!timeline_stale(&s, 62_094_996));
    }

    #[test]
    fn a_stale_player_advances_from_the_position_we_saw() {
        // NetEase resets Position to 0 on a new track but leaves
        // LastUpdatedTime old: progress should run from 0:00, not "--:--"
        // and not jump to the end.
        let mut clock = PositionClock::default();
        let s = snap(true, 0, 249_915, 62_084_996, 1.0);
        assert_eq!(clock.position(&s, 64_474_078), 0);
        assert_eq!(clock.position(&s, 64_484_078), 10_000);
        assert_eq!(clock.position(&s, 64_724_078), 249_915);
        // A new track resets the reported position to 0: re-anchor.
        clock.reset();
        let next = snap(true, 0, 200_000, 62_084_996, 1.0);
        assert_eq!(clock.position(&next, 64_724_078), 0);
        assert_eq!(clock.position(&next, 64_734_078), 10_000);
        // Once the player refreshes its timeline, trust it again.
        let fresh = snap(true, 50_000, 200_000, 64_734_078, 1.0);
        assert_eq!(clock.position(&fresh, 64_744_078), 60_000);
    }

    #[test]
    fn a_player_stuck_at_zero_still_advances() {
        // Fresh timestamps but Position always 0: progress must still run.
        let mut clock = PositionClock::default();
        let first = snap(true, 0, 190_958, 64_474_078, 1.0);
        assert_eq!(clock.position(&first, 64_474_078), 0);
        assert_eq!(clock.position(&first, 64_479_078), 5_000);
        assert_eq!(clock.position(&first, 64_484_078), 10_000);
        // Paused: freezes where it reached and does not keep counting up.
        let mut paused = first.clone();
        paused.playing = false;
        assert_eq!(clock.position(&paused, 64_489_078), 15_000);
        assert_eq!(clock.position(&paused, 64_499_078), 15_000);
        // Playing again resumes from the frozen time, not from 0:00.
        assert_eq!(clock.position(&first, 64_504_078), 20_000);
    }

    #[test]
    fn collapsing_the_panel_does_not_rewind_a_zero_player() {
        // No draws happen while the island is collapsed for 30 s; the local
        // clock keeps counting from the anchor instead of starting at 0:00.
        let mut clock = PositionClock::default();
        let s = snap(true, 0, 200_000, 1_000, 1.0);
        assert_eq!(clock.position(&s, 60_000), 0);
        assert_eq!(clock.position(&s, 90_000), 30_000);
    }

    #[test]
    fn clock_before_update_does_not_go_backwards() {
        assert_eq!(estimate_position(&snap(true, 5_000, 200_000, 10_000, 1.0), 9_000), 5_000);
    }

    fn s(id: &str, playing: bool, at: u64) -> SessionState {
        SessionState { id: id.into(), playing, last_active_ms: at }
    }

    #[test]
    fn picker_prefers_playing_session_over_windows_current() {
        let list = [s("spotify", false, 50), s("chrome", true, 10)];
        assert_eq!(pick_session(&list, Some("spotify")), Some(1));
    }

    #[test]
    fn picker_takes_most_recently_started_of_several_playing() {
        let list = [s("a", true, 10), s("b", true, 90), s("c", true, 40)];
        assert_eq!(pick_session(&list, None), Some(1));
    }

    #[test]
    fn picker_falls_back_to_current_then_most_recent() {
        let list = [s("a", false, 10), s("b", false, 90)];
        assert_eq!(pick_session(&list, Some("a")), Some(0));
        assert_eq!(pick_session(&list, None), Some(1));
        assert_eq!(pick_session(&[], None), None);
    }

    #[test]
    fn non_finite_rates_cannot_jump_to_the_end_or_reset_the_time() {
        for rate in [f64::INFINITY, f64::NEG_INFINITY, f64::NAN, -1.0, 0.0] {
            let track = snap(true, 4200, 8000, 50, rate);
            assert_eq!(estimate_position(&track, 50), 4200);
            assert_eq!(estimate_position(&track, 1050), 4200);
        }
    }

    #[test]
    fn large_stream_positions_keep_their_low_bits_and_saturate() {
        let pos = (1u64 << 53) + 1;
        assert_eq!(estimate_position(&snap(false, pos, 0, 0, 1.0), 5), pos);
        assert_eq!(estimate_position(&snap(true, pos, 0, 0, 0.5), 3), pos + 1);
        assert_eq!(estimate_position(&snap(true, u64::MAX - 1, 0, 0, 2.0), 3), u64::MAX);
    }

    #[test]
    fn the_current_player_wins_a_tie_regardless_of_enumeration_order() {
        let mut players = [s("music", true, 80), s("browser", true, 80)];
        assert_eq!(pick_session(&players, Some("music")), Some(0));
        players.reverse();
        assert_eq!(pick_session(&players, Some("music")), Some(1));
        players[0].last_active_ms += 1;
        assert_eq!(pick_session(&players, Some("music")), Some(0));
    }

    #[test]
    fn a_case_change_does_not_lose_the_current_application() {
        let list = [s("Tunes.EXE", false, 1), s("other", false, 2)];
        assert_eq!(pick_session(&list, Some("tunes.exe")), Some(0));
        assert_eq!(pick_session(&list, Some("closed")), Some(1));
    }

    #[test]
    fn a_paused_current_session_does_not_win_against_active_playback() {
        let list = [s("browser", false, 100), s("music", true, 2), s("other", true, 1)];
        assert_eq!(pick_session(&list, Some("browser")), Some(1));
        assert_eq!(pick_session(&list, None), Some(1));
        assert_eq!(pick_session(&[], Some("browser")), None);
    }

    #[test]
    fn a_seek_just_beyond_the_jitter_window_moves_immediately() {
        let last = 10_000;
        let edge = last - BACK_JITTER_MS;
        assert_eq!(steady_position(Some(last), edge, true), last);
        assert_eq!(steady_position(Some(last), edge - 1, true), edge - 1);
        assert_eq!(steady_position(Some(last), edge, false), edge);
        assert_eq!(steady_position(Some(last), last + 1, true), last + 1);
    }

    #[test]
    fn a_stale_thumbnail_cannot_replace_new_art_during_retries() {
        let old = "previous";
        let mut shown = Some("current");
        for attempt in 0..ART_RETRIES {
            assert!(art_retry_due(attempt));
            shown = choose_art(Some(old), shown, Some(&old), false);
            assert_eq!(shown, Some("current"));
        }
        assert_eq!(choose_art(None, shown, Some(&old), true), Some("current"));
        assert_eq!(choose_art(Some("better"), shown, Some(&old), true), Some("better"));
    }
}
