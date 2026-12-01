# Fleet brand assets

Created 2026-10-28 with the built-in image_gen tool.

## Selected avatar

The owner selected the `f_` terminal mark on an apricot background on 2026-10-28, replacing the first ribbon-based direction.

- `fleet-slack-avatar-v2.png`: 1254 × 1254 PNG, copied from the exact image attached in the selection message. Use this image as the Slack app icon.
- `prompts-v2.md`: the exact generation prompt and selection provenance. Generated with the built-in image_gen tool; no regeneration after selection.

The lowercase `f` and underscore connect Fleet to its terminal-native workflow. The apricot and charcoal retain the interface's palette.

## Project logo

The avatar is live as the Slack app icon. The project logo comes from there, not from the generated file:

- `fleet-logo.png`: 512 × 512 PNG, the `_512` variant of the fleet app icon downloaded from Slack on 2026-10-30. The README shows it at 128 px.
- `fleet-social-preview.png`: 1280 × 640 PNG, the `_1024` variant scaled to 640 px and padded with its background colour (#FBAC7B), for the GitHub social preview.

Slack re-encodes the upload, so its bytes differ from `fleet-slack-avatar-v2.png`; the mark is the same.

## Earlier exploration, not selected

- `fleet-slack-avatar-v1.png`: 1254 × 1254, opaque PNG. Earlier ribbon-based proposal, not selected.
- `fleet-logo-light-v1.png`: 2172 × 724, opaque PNG. Horizontal logo with lowercase wordmark on a light background.
- `prompts-v1.md`: the exact generation prompts and discarded-experiment notes.

## Direction and source evidence

Fleet coordinates agents and task threads through one chief of staff; Slack delivers escalated questions, approvals and ready PRs. See [README](../../README.md), [concepts](../../docs/concepts.md) and [Slack integration](../../docs/slack.md).

The three related pennant forms suggest agents moving in formation and form a compact F. This is a proposed identity, not an existing project mark. Warm apricot #FAB283 and charcoal reflect the terminal UI; the current title and primary accent are RGB (250, 178, 131) in [board/style.rs](../../crates/fleet/src/board/style.rs).

## Slack use

Upload `fleet-slack-avatar-v2.png` in the Fleet app's icon settings. The source image is square and has no pre-rounded corners. Slack requires app icons between 512 × 512 and 2000 × 2000 pixels and recommends a simple mark that works at 36 × 36, with little text and no baked-in rounded corners.

Sources: [icon size requirements](https://docs.slack.dev/reference/methods/apps.icon.set), [app design guidance](https://docs.slack.dev/concepts/app-design/).

## Validation and limits

Both selected PNGs were visually inspected and their dimensions and alpha metadata checked. The wordmark reads `fleet`. The avatar meets Slack's documented dimension bounds and is the live fleet app icon. These are raster assets, not vector masters. Two transparent logo attempts showed yellow edge artifacts and were discarded; the delivered horizontal logo intentionally uses a light opaque background.

No application source, configuration, existing plan or Slack workspace was changed.

