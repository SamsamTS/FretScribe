# Prompt 31 progress (delete when done). Spec: project doc claude/31-harmony-analysis.md

- [x] A: audit
- [x] B1: beat tracker (analysis::harmony::beats)
- [x] B2: chroma, chords, key
- [x] B3: downbeats, API, edge cases; tests in dev/tests/tests/it/harmony.rs (11 pass)
- [x] C: demo harmony_demo (run under Xvfb on synthetic audio; 4.6 min analysed in 1.4 s release, 2 cores)
- [ ] D: tests complete, CONTRACT_CHANGES, final checks

Branch feat/31-harmony from main. Cloud build: apt libasound2-dev; `--profile fast-test`.

## Audit (code vs prompt)
- beatfit: `onset_envelope` is one band (60..5000 Hz, hop 512); no low band, no beat tracker.
  `fit_measures` is a per-measure shift Viterbi over an existing grid. `estimate_tempo` returns <=3 (bpm, score).
  Low band needs a band-parameterised envelope (extend beatfit).
- Spectrogram: params free (hop, range, bins/semitone, q); cost falls with larger hop. Value = (dB - floor)/(ceil - floor),
  grid relative to A4=440. Reference offset: pass `min_midi = lo + cents/100` instead of shifting rows.
- pitchref: `estimate_reference(mono, sr, region, opts)` -> cents within +-50, confidence.
- ui: `GridOverlay` needs a TempoMap (beats even within a bar) -> demo draws tracked beats with `LineBatch`.
  `SpectrogramView::show(ui, &TimelineView, &PitchView, &mut SpectroCache)`; `ViewController` in ui::nav.
- audio: `decode_file` (mono + interleaved), `Player` (set_prepared_tracks, play/pause/seek/position_sec): small, do it.
- Demo smoke test: pure row preparation in dev/demos/examples/shared/, included by path from dev/tests.

## Decisions / measurements
- Beat DP: state (frame, lag), BEAT_COST 0.2 (lower lets flux ripple create beats), start-tempo candidates scored by F-measure.
- Beats (20 ms jitter): median 9-10 ms, p95 <= 29 ms, constant/accel/rit/S/rubato, no hint and 5% hint.
- Chords 100% (bar), 98% (beat), 94% (mixed), 100% at 432/442. Downbeats recall/precision 1.00, also 55->72.
- Modulation found within 1 beat. Silence/noise/drums: no chord.

## Next
Final checks: cargo clippy --workspace --all-targets, cargo test --release --workspace; then delete this file.
