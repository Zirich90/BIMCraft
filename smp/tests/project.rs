//! Explicit acceptance tests against the installed ABI and a built desktop CLI.
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

fn smp() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}
fn run(plugins: &Path, args: &[&str], cmds: &[(&str, Value)]) -> Vec<Value> {
    let cli = std::env::var_os("BIMCRAFT_TEST_CLI")
        .map(PathBuf::from)
        .unwrap_or_else(|| smp().join("../target/debug").join(format!("bimcraft-cli{}", std::env::consts::EXE_SUFFIX)));
    let mut cmd = Command::new(cli);
    cmd.env("BIMCRAFT_PLUGINS", plugins).arg("run").args(args);
    for (id, p) in cmds {
        cmd.arg("--cmd").arg(format!("{id} {p}"));
    }
    let out = cmd.output().unwrap();
    assert!(out.status.success(), "{}\n{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    String::from_utf8(out.stdout).unwrap().lines().map(|line| serde_json::from_str(line).unwrap()).collect()
}
fn install() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let status =
        Command::new(env!("CARGO_BIN_EXE_bimcraft-smp")).env("BIMCRAFT_PLUGINS", dir.path()).args(["install", "--all"]).status().unwrap();
    assert!(status.success());
    fs::write(dir.path().join("state.json"), r#"{"permissions":{"smp-documents":["files"],"smp-overview":["files"]}}"#).unwrap();
    dir
}
fn example(script: &str, id: &str) -> Value {
    let path = smp().join("scripts").join(script).join("plugin.json");
    let m: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    m["functions"].as_array().unwrap().iter().find(|f| f["id"] == id).unwrap()["params"]["examples"][0].clone()
}
#[test]
#[ignore = "requires a built BIMCraft CLI and wasm32-unknown-unknown"]
fn openings_detectors_and_coverage() {
    let tmp = install();
    let model = tmp.path().join("sample.bimc");
    let r = run(
        tmp.path(),
        &["--sample"],
        &[
            ("elements", json!({"category":"door","limit":1})),
            ("elements", json!({"category":"room","limit":1})),
            ("save", json!({"path":model})),
        ],
    );
    let door = r[0]["elements"][0]["id"].clone();
    let room = r[1]["elements"][0]["id"].clone();
    for (name, n) in [("access", 4), ("manual", 1), ("cameras", 1), ("security", 2), ("alarm", 1)] {
        let id = format!("plugin:smp-openings:{name}");
        let mut p = example("openings", name);
        p["openings"] = json!([door]);
        for device in p["devices"].as_array_mut().unwrap() {
            if device["face"] == "choose" {
                device["face"] = json!("swing");
            }
        }
        let mut apply = p.clone();
        apply["apply"] = true.into();
        let r = run(tmp.path(), &[model.to_str().unwrap()], &[(&id, p), (&id, apply.clone()), (&id, apply)]);
        assert_eq!(r[1]["ids"], json!([]));
        assert_eq!(r[2]["ids"].as_array().unwrap().len(), n);
        assert_eq!(r[3]["ids"], json!([]));
    }
    let manifest: Value = serde_json::from_slice(&fs::read(smp().join("scripts/openings/plugin.json")).unwrap()).unwrap();
    let security = manifest["functions"].as_array().unwrap().iter().find(|f| f["id"] == "security").unwrap();
    assert!(security["label"].as_str().unwrap().contains("СМК"));
    let params = &security["params"];
    let index = params["x-bimcraft-presets"].as_array().unwrap().iter().position(|v| v == "Только СМК").unwrap();
    let mut contact = params["examples"][index].clone();
    assert_eq!(contact["devices"][0]["face"], "choose");
    contact["devices"][0]["face"] = json!("opposite");
    contact["openings"] = json!([door]);
    contact["apply"] = json!(true);
    let command = "plugin:smp-openings:security";
    let r = run(
        tmp.path(),
        &[model.to_str().unwrap()],
        &[(command, contact.clone()), (command, contact), ("opening_context", json!({"ids":[door]}))],
    );
    assert_eq!(r[1]["ids"].as_array().unwrap().len(), 1);
    assert_eq!(r[2]["ids"], json!([]));
    let devices = r[3]["openings"][0]["installed"].as_array().unwrap();
    assert_eq!(devices.len(), 1);
    assert_eq!(devices[0]["family"], "Magnetic Door Contact");
    let p = json!({"rooms":[room],"kind":"smoke","apply":true});
    let r = run(
        tmp.path(),
        &[model.to_str().unwrap()],
        &[
            ("plugin:smp-detectors:run", p.clone()),
            ("plugin:smp-detectors:run", p),
            ("plugin:smp-coverage:run", json!({"views":[],"show":true})),
        ],
    );
    assert!(r[2]["report"].as_str().unwrap().contains("добавлено 0"));
}
#[test]
#[ignore = "requires a built BIMCraft CLI and wasm32-unknown-unknown"]
fn line_and_report_workflows() {
    let tmp = install();
    let p = json!({"devices":[100003,100004],"source":100003,"system":"СПС","profile":"sps","mark_prefix":"A","apply":true});
    let r = run(
        tmp.path(),
        &[],
        &[("component", json!({"family":"Fire Alarm Panel","at":[0,0]})), ("component", json!({"family":"Smoke Detector","at":[1000,0]}))],
    );
    let a = r[0]["id"].clone();
    let b = r[1]["id"].clone();
    let mut p = p;
    p["source"] = a.clone();
    p["devices"] = json!([a, b]);
    let r = run(
        tmp.path(),
        &[],
        &[
            ("component", json!({"family":"Fire Alarm Panel","at":[0,0]})),
            ("component", json!({"family":"Smoke Detector","at":[1000,0]})),
            ("plugin:smp-network:connect", p.clone()),
            ("plugin:smp-network:connect", p),
            ("plugin:smp-journal:run", json!({})),
            ("plugin:smp-overview:run", json!({"path":tmp.path().join("a4.pdf")})),
            ("plugin:smp-overview:layout", json!({"paper":"a3","groups_per_block":2,"inline_terminal":false,"apply":true})),
            ("low_voltage_graphics", json!({})),
            ("plugin:smp-overview:run", json!({"paper":"project","path":tmp.path().join("project.pdf")})),
        ],
    );
    assert_eq!(r[2]["id"], r[3]["id"]);
    assert_eq!(r[5]["pages"], 1);
    assert_eq!(r[7]["overview"], json!({"groups_per_block":2,"inline_terminal":false}));
    assert_eq!(r[7]["paper"], "a3");
    assert_eq!(r[8]["pages"], 1);
    assert!(fs::read(tmp.path().join("a4.pdf")).unwrap().starts_with(b"%PDF"));
}
