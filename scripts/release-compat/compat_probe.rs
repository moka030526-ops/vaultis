//! Cross-version probe for scripts/release-compat/run.sh. This one file is compiled as a
//! `vaultis-core` example against two releases. Each build can create, edit, compact and
//! dump a vault; the dumps of one vault taken by the two builds must be byte-identical.
//! It is not part of the workspace: run.sh copies it into each worktree it builds.
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use vaultis_core::crypto::KdfParams;
use vaultis_core::records::{
    self, Account, AssetLiability, GeneralDocument, Instruction, RealEstate, TaxFiling, TrustWill, Urgent, ZakatEntry,
};
use vaultis_core::vault::{CompactOptions, OpenVault};

const PW1: &[u8] = b"compat-pw-one";
const PW2: &[u8] = b"compat-pw-two";

fn pmv(dir: &Path) -> PathBuf {
    dir.join("vault.pmv")
}

fn ids_file(dir: &Path) -> PathBuf {
    PathBuf::from(format!("{}.ids", dir.display()))
}

fn src_dir(dir: &Path) -> PathBuf {
    let d = PathBuf::from(format!("{}.src", dir.display()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn push_id(dir: &Path, id: &str) {
    let mut s = std::fs::read_to_string(ids_file(dir)).unwrap_or_default();
    s.push_str(id);
    s.push('\n');
    std::fs::write(ids_file(dir), s).unwrap();
}

fn read_ids(dir: &Path) -> Vec<String> {
    std::fs::read_to_string(ids_file(dir)).unwrap_or_default().lines().map(str::to_string).collect()
}

fn fnv(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in bytes {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

fn pseudo_random(len: usize, seed: u64) -> Vec<u8> {
    let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    (0..len)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 24) as u8
        })
        .collect()
}

fn write_src(dir: &Path, name: &str, body: &[u8]) -> PathBuf {
    let p = src_dir(dir).join(name);
    std::fs::write(&p, body).unwrap();
    p
}

/// Give every empty string field a distinct value, so every field of the record carries
/// data through the round trip. Ids, history and document links are left alone.
fn fill(v: &mut serde_json::Value, path: &str, n: &mut u32) {
    match v {
        serde_json::Value::String(s) if s.is_empty() => {
            *n += 1;
            *s = format!("{path}#{n} \u{fc}\u{2713} \"q\" \\ end");
        }
        serde_json::Value::Object(m) => {
            for (k, x) in m.iter_mut() {
                if matches!(k.as_str(), "id" | "history" | "documents" | "file") {
                    continue;
                }
                fill(x, &format!("{path}.{k}"), n);
            }
        }
        serde_json::Value::Array(a) => {
            for x in a.iter_mut() {
                fill(x, path, n);
            }
        }
        _ => {}
    }
}

fn filled<R: serde::Serialize + serde::de::DeserializeOwned>(rec: R, tag: &str) -> R {
    let mut v = serde_json::to_value(&rec).expect("record to json");
    let mut n = 0;
    fill(&mut v, tag, &mut n);
    serde_json::from_value(v).expect("record from json")
}

fn create(dir: &Path) {
    std::fs::create_dir_all(dir).unwrap();
    let mut ov = OpenVault::create(pmv(dir), PW1, PW2, KdfParams::default()).expect("create");

    let small = write_src(dir, "small.txt", "small document \u{1F4C4} bytes\n".as_bytes());
    let big = write_src(dir, "big.bin", &pseudo_random(3 * 1024 * 1024 + 17, 7));
    let gone = write_src(dir, "gone.bin", &pseudo_random(200_000, 9));
    let gdoc = write_src(dir, "gdoc.bin", &pseudo_random(70_000, 13));
    let d_small = ov.add_document("taxes/2024", "small.txt", &small).expect("add small");
    let d_big = ov.add_document("real-estate/compat", "big.bin", &big).expect("add big");
    let d_gone = ov.add_document("trust-wills/compat", "gone.bin", &gone).expect("add gone");
    let d_gdoc = ov.add_document("general/compat", "gdoc.bin", &gdoc).expect("add gdoc");
    for id in [&d_small, &d_big, &d_gone, &d_gdoc] {
        push_id(dir, id);
    }

    let mut tax = filled(TaxFiling::new().unwrap(), "tax");
    tax.documents.push(d_small.clone());
    records::upsert(&mut ov.vault.tax_filings, tax);
    let mut re = filled(RealEstate::new().unwrap(), "re");
    re.documents.push(d_big.clone());
    records::upsert(&mut ov.vault.real_estate, re);
    let mut tw = filled(TrustWill::new().unwrap(), "tw");
    tw.file = Some(d_gone.clone());
    records::upsert(&mut ov.vault.trust_wills, tw);
    let mut gd = filled(GeneralDocument::new().unwrap(), "gdoc");
    gd.file = Some(d_gdoc.clone());
    records::upsert(&mut ov.vault.general_documents, gd);
    records::upsert(&mut ov.vault.urgent, filled(Urgent::new().unwrap(), "urg"));
    records::upsert(&mut ov.vault.instructions, filled(Instruction::new().unwrap(), "ins"));
    records::upsert(&mut ov.vault.assets, filled(AssetLiability::new().unwrap(), "asset"));
    records::upsert(&mut ov.vault.accounts, filled(Account::new().unwrap(), "acct"));
    records::upsert(&mut ov.vault.zakat, filled(ZakatEntry::new().unwrap(), "zakat"));
    ov.vault.settings = filled(ov.vault.settings.clone(), "settings");
    ov.save().expect("first save");

    // An edit, so the history holds a diff with an old and a new value.
    let mut acct = ov.vault.accounts[0].clone();
    acct.password = "second-password".into();
    records::upsert(&mut ov.vault.accounts, acct);
    ov.save().expect("second save");

    // A removed document: its frames stay in the volume until a compaction. Core refuses
    // to remove a document a record still links to, so unlink it first, as the app does.
    let mut tw = ov.vault.trust_wills[0].clone();
    tw.file = None;
    records::upsert(&mut ov.vault.trust_wills, tw);
    ov.remove_document(&d_gone).expect("remove");
    ov.save().expect("third save");
    println!("created {}", dir.display());
}

fn modify(dir: &Path, tag: &str) {
    let mut ov = OpenVault::open(pmv(dir), PW1, PW2).expect("open writable");
    let src = write_src(dir, &format!("{tag}.bin"), &pseudo_random(1_500_000, u64::from(tag.len() as u32) + 101));
    let d_new = ov.add_document("taxes/2025", &format!("{tag}.bin"), &src).expect("add");
    push_id(dir, &d_new);

    let mut tax = ov.vault.tax_filings[0].clone();
    let dropped: Vec<String> = tax.documents.drain(..).collect();
    tax.documents.push(d_new);
    tax.notes = format!("{tag}: notes edited");
    records::upsert(&mut ov.vault.tax_filings, tax);
    for id in &dropped {
        ov.remove_document(id).expect("remove dropped");
    }
    let mut acct = ov.vault.accounts[0].clone();
    acct.password = format!("{tag}-password");
    records::upsert(&mut ov.vault.accounts, acct);
    let mut re = ov.vault.real_estate[0].clone();
    re.comments = format!("{tag}: comments edited");
    records::upsert(&mut ov.vault.real_estate, re);
    records::upsert(&mut ov.vault.urgent, filled(Urgent::new().unwrap(), &format!("{tag}-urg")));
    ov.save().expect("save");
    println!("modified {} ({tag}), removed {} document(s)", dir.display(), dropped.len());
}

fn compact(dir: &Path, opts: &CompactOptions) {
    let mut ov = OpenVault::open(pmv(dir), PW1, PW2).expect("open writable");
    let before = ov.compact_dry_run(opts);
    let report = ov.compact(opts).expect("compact");
    let after = ov.compact_dry_run(opts);
    println!(
        "compacted {}: dry run said {} bytes / {} history; freed {} bytes, removed {} history; dry run now {} bytes / {} history",
        dir.display(),
        before.bytes_reclaimed,
        before.history_removed,
        report.bytes_reclaimed,
        report.history_removed,
        after.bytes_reclaimed,
        after.history_removed
    );
}

fn dump(dir: &Path) {
    let ov = OpenVault::open_read_only(pmv(dir), PW1, PW2).expect("open read-only");
    let raw = std::fs::read(pmv(dir)).unwrap();
    let mut out = String::new();
    let prefix: String = raw[..21].iter().map(|b| format!("{b:02x}")).collect();
    writeln!(out, "header-prefix {prefix}").unwrap();
    let all = CompactOptions { volume: true, json: true, history_cutoff: None, drop_all_history: true };
    let dry = ov.compact_dry_run(&all);
    writeln!(out, "reclaimable bytes={} history={}", dry.bytes_reclaimed, dry.history_removed).unwrap();
    // Every open, read-only too, sets `last_opened_at` to now in both versions, so two
    // dumps a second apart differ there. Mask it; everything else must match exactly.
    let mut v = serde_json::to_value(&ov.vault).unwrap();
    v["last_opened_at"] = serde_json::Value::String("<the time of this open>".into());
    // Releases up to 0.8.1 do not know a login's dates and earlier values, so leave those
    // out of the comparison.
    for kind in ["accounts", "real_estate"] {
        for rec in v[kind].as_array_mut().into_iter().flatten() {
            rec.as_object_mut().unwrap().retain(|key, _| !key.ends_with("_versions"));
        }
    }
    writeln!(out, "{}", serde_json::to_string_pretty(&v).unwrap()).unwrap();
    for id in read_ids(dir) {
        match ov.read_document(&id) {
            Ok(b) => writeln!(out, "doc {id} path={:?} len={} fnv={:016x}", ov.doc_path(&id), b.len(), fnv(&b)).unwrap(),
            Err(_) => writeln!(out, "doc {id} path={:?} absent", ov.doc_path(&id)).unwrap(),
        }
    }
    print!("{out}");
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let dir = Path::new(&args[2]);
    match args[1].as_str() {
        "create" => create(dir),
        "modify" => modify(dir, &args[3]),
        "compact-volume" => {
            compact(dir, &CompactOptions { volume: true, json: false, history_cutoff: None, drop_all_history: false })
        }
        "compact-history" => {
            compact(dir, &CompactOptions { volume: false, json: true, history_cutoff: None, drop_all_history: true })
        }
        "dump" => dump(dir),
        "badpw" => match OpenVault::open_read_only(pmv(dir), b"not-the-password", PW2) {
            Ok(_) => {
                eprintln!("CONTROL FAILED: a wrong password opened the vault");
                std::process::exit(1);
            }
            Err(_) => println!("wrong password refused"),
        },
        other => panic!("unknown mode {other}"),
    }
}
