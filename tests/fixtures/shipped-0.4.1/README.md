# Shipped content as of 0.4.1

A byte-for-byte copy of the content Sylvia GM 0.4.1 shipped, in the repository's own layout:

- SRD Lite 0.3.29 and its SRD 5.2.1 reference (`rulesets/srd-lite`);
- Riichi Mahjong 0.1.1 and its source;
- the Severed Lands Setting;
- the bundled Campaign Plans;
- `app-data/campaign`;
- the Python 0.4.1 owner's Windows `startup` session recording
  (`recordings/windows/startup.recording.json`, the comparison tool's reference until SRD Lite
  0.3.30 re-recorded it), whose package tables are the records and tool schemas 0.4.1 installed.

`BundledSources::from_repository_root` reads it like a checkout.

**Who reads it.** Tests whose vectors the frozen Python 0.4.1 recorded on that content, where the subject is the Rust port's behaviour (archives, materializers, Plans, saved data, rules updates), not what Sylvia ships today. When the shipped content changes, such as an SRD Lite bump, these tests keep checking the port against Python on the inputs Python saw. The tests about what ships now read the live tree instead, and are re-recorded under `SYLVIA_RERECORD_VECTORS` (see `docs/rust-port/comparison-tool.md`).

**Never edit these files.** They are the recorded vectors' inputs. Git stores each file once, so this copy adds nothing to the repository's size while it matches the live tree.
