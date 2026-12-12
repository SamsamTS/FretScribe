# Prompt 31 progress (delete when done). Spec: project doc claude/31-harmony-analysis.md

- [x] A: audit
- [ ] B1: beat tracker (analysis::harmony::beats)
- [ ] B2: chroma, chords, key
- [ ] B3: downbeats, API, edge cases
- [ ] C: demo harmony_demo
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

## Next
B1.
