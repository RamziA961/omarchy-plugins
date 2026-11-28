# airflow to-do

## Custom curves

The four curves (Quiet, Balanced, Performance, Full) are fixed in
`src/control.rs`. Let people tune them, or add their own, in the config.

- [ ] Decide the shape first. Probably a `[profiles.<name>]` table per
      profile with a list of points, such as
      `points = [[40, 30], [55, 40], [65, 55], [75, 75], [85, 100]]`
      (°C, percent). A table named like a built-in one replaces it; a new
      name adds a profile. BIOS can't be redefined.
- [ ] Check every curve when the config loads: at least one point,
      temperatures rising, speeds within 0–100% and never falling as the
      temperature rises. A bad curve is reported in the log and left out,
      as a misspelled setting is, without turning control off for the
      others.
- [ ] Keep the rules every profile follows whatever the curve says: the
      `min` floor, full speed at 90°C or with no CPU reading, the slow fall
      and the dead band.
- [ ] The profile list stops being fixed: the daemon sends the names it
      has, the panel builds its buttons from them (watch the width with
      more than five), `airflow profile` accepts them, and the saved
      profile falls back to BIOS if it no longer exists.
- [ ] The config template and the README's profile table cover it, and
      tests keep the template in step with the defaults, as now.

## Switch profiles automatically

Pick a profile by what the machine is doing, such as Performance while a
game or a build runs and Quiet otherwise.

- [ ] Decide what triggers a switch. Candidates: a named program running
      (`steam`, `cargo`), sustained CPU or GPU load, the time of day, or
      Omarchy's power profile. Start with one; programs running is the
      easiest to understand.
- [ ] Rules in the config, such as
      `[[auto]] when = "running"  program = "cargo"  profile = "performance"`,
      checked in order, with a fallback profile when none match.
- [ ] A profile picked by hand wins until it's changed back to
      "automatic", or for a set time, so the automation never fights you.
      The panel shows which is in charge.
- [ ] Don't flap: a trigger has to hold for a few seconds before
      switching, and the switch back waits longer, as the fans' slow fall
      does.
- [ ] Every automatic switch is logged with its reason, and shows in the
      panel and the tooltip.
