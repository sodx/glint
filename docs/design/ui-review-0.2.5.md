# Glint window review, before 0.2.5

Scope: the features added since v0.2.0 (tests as a run kind, handled errors, findings,
compare with the last good run, replay and copy actions, the version menu, the phones
listener, Electron and React Native runs, language and file marks). Viewed at about 480 px
and 1280 px, light and dark, on a sandbox glintd filled with the e2e examples and a failing
node test run.

## Priority findings

1. **Narrow run head collides (high).** At 480 px the run's sibling links and "Compare with
   last good run" run under the search control and are cut off. Fixed: below 640 px the run
   head wraps and the siblings take their own line.
2. **Problem row actions disagree (high).** Each problem offered "Compare" as a quiet link and
   "Open latest" as a filled button; findings used a filled "Open". Fixed: both row actions are
   quiet links, and findings "Open" sits in the same action slot.
3. **Test runner is offered in one place only (medium).** "Copy as test" on a request has a
   runner choice; the same action on an exception did not. Fixed: the exception offers the
   same runner choice beside it.
4. **Run-level actions are spread across three places (medium, not changed).** Compare sits in
   the run head; Copy as curl, Replay and Copy as test sit in the request pane; Copy as test and
   Copy for agent sit in the exception pane. Moving them into one run action bar changes where
   each action is found and needs its own pass with the request and exception panes.
5. **Problems groups use two shapes (medium, not changed).** Expected failures and findings are
   folded groups with the same markup, but their summaries and footers differ in length and
   sentence shape, and handled errors have no group at all (they carry a "handled" line in the
   row). A single group pattern needs a decision on whether handled errors should be grouped.
6. **Marks (low, not changed).** Language, framework and file marks share one size token
   (`--icon-mark`), one muted ink and a 4 px gap. They are consistent in the run switch and
   Runs menu; the file lines in Code were not checked closely at 480 px.
7. **Copy (low).** Sentence case holds in the visible UI. The one em dash found is in a code
   comment, not in copy.

## Checked and left alone

- Empty, loading and error states for Problems and the update check read clearly.
- Light and dark contrast of the status line and the problem rows is within the token rules.
- Keyboard access: the new controls are real buttons and links with labels.
