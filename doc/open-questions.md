# Open questions

Decisions nobody has made yet. Each has a suggested answer; the code works
without deciding. Remove an entry once it is decided (and note where the
decision lives).

## Vision (`crates/gameplay-vision`)

1. **COCO weights under AGPL.** The pretrained YOLOv8 weights are converted
   from Ultralytics (AGPL-3.0). Fine for experiments, since they are
   downloaded at run time and never shipped? Suggested: experiments only;
   our own models are trained from scratch.
2. **Frames outside a wave** (lobby, results screen, practice area): exclude
   them from labeling, or keep them as frames with nothing to find?
   Suggested: keep a few as negatives, tag the rest out.
3. **Alert icons and names drawn over the scene**: label them or skip them?
   Suggested: skip, and leave the HUD alone.
4. **Where detector training runs**: AgentZero (PyTorch) or elsewhere?
   Suggested: AgentZero, as a teacher model for `prelabel`.
5. **3D stage geometry**: extracted from the game, or only what we build
   ourselves from recordings? Suggested: only our own.
6. **Boxing Steel Eel and Fish Stick**: one box for the whole boss or boxes
   for its parts?

## Labeling (Inkspector's Label mode)

7. **Frames checked and found empty**: keep them as `{"frame": n, "boxes": []}`
   so they count as labeled? Today deleting every box removes the line.
8. **Accepting a model box** drops its `score`. Keep it?

## Cuttlefish

9. **Sources** to supply: the "Next Wave: Overfishing Fundamentals" file,
   Lenny's repository. (The Overfishing Wiki's importer came on 2026-10-19:
   `cuttlefish ingest overfishing`, reading the site `--site` or
   `[cuttlefish] overfishing_site` names.)
10. **A community's review channel**: its admins must agree before its
    messages are used. Anonymize author names?
11. **Inkipedia**: its robots.txt blocks AI crawlers; ask its admins or use a
    dump they publish (CC BY-NC-SA).
12. **Glossary**: Chinese, Spanish, Russian and French names should come from
    the community.
13. **`digest.md`**: the short fundamentals summary sent with every request
    is still to be written.
14. **YouTube ranges** start at a keyframe near `start_s`;
    `--force-keyframes-at-cuts` would make them exact but re-encodes.
15. **Comment author**: saved as `user` and shown as "You"; use a real name?
16. **Object label code** lives in `crates/grizzco-lab/src/inspect/objects.rs` and again in
    `gameplay-vision`; move one reader into `gameplay-data` (shared with
    Python)?

## Vision app

17. **Tracker settings with a frame step**: with every 2nd frame, most COCO
    tracks last only 1–4 frames. Scale the tracker's age/hits with the step,
    or expose them in the UI?
18. **Minimum score for "Send to labels"**: today every box above 0.25 is
    written. Add a field?
19. **Run history**: only the last run per segment is kept. Keep several (for
    example CPU vs GPU on the same range)?

## Cuttlefish knowledge

20. **Deleting documents**: the crate can't delete a document yet, so the
    Knowledge tab has no delete. Add it?
25. **The Overfishing Wiki's weight**: its pages weigh 1.0, as Inkipedia's,
    though high-level players tested what they say (guides weigh 1.15).
    Suggested: keep 1.0 until answers show its passages losing to weaker
    sources.
26. **The Overfishing Wiki's table of names** (他言語 用語辞典: Japanese,
    English, Chinese and Korean names, some of them community names) is not
    stored, since answers never cite name lists. Offer its Chinese and
    English names to the slang suggestions for approval? Suggested: yes, as
    pending suggestions only, never as official names.

## Predictor

21. **Frame numbers of a range**: does `agentzero-predict --start-s` number
    frames from the video's start or the range's? The page guesses from the
    first frame (`frame_offset` in `run.json`); the contract should say.
22. **Camera turn of the truth**: the IDM writes `camera_turn`, the recorded
    labels have none, so its agreement shows "no truth". Compute it from the
    gyro, stick and the session's sensitivities (in `gameplay-data`, the same
    formula as AgentZero)?
23. **3D controller**: `controller3d.js` drives one canvas (the Studio's); the
    Predictor shows a copy of the flat drawing instead. Make the 3D view an
    instance per canvas?
24. **Runs per video**: one per video and checkpoint (a new range replaces
    the old one). Keep several ranges?
