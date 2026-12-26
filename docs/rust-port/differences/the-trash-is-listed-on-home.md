# The Trash is a list on Home

- Part: Playing
- Why: a campaign moved to the Trash could only be restored or deleted while it was still open. Once
  another campaign was opened, nothing listed it any more, and its exported file was refused (#1477).
- Test: `tests/campaign_trash.cjs` (the `campaign-trash` browser session);
  `crates/sylvia-app/tests/purge_recovered_campaign.rs`; `tests/frontend_home.browser.cjs`.

Home lists the campaigns in the Trash below the archived ones, each with Restore and Delete
permanently. Deleting a campaign also gives its disk space back: the profile's file is rewritten when
the deletion leaves more than 1 MB unused in it.

Recovering the file of a campaign that is in the Trash says so, and how to get the campaign back.
While a chosen file is read, the page says that it is being read (#1480). A campaign in the Trash is
called that and not "tombstoned" (#1478), and what happened to one campaign no longer stands in
Settings under the next one (#1479).
