//! Drives the `texturecraft-cli` binary.

use std::path::Path;
use std::process::Output;

use serde_json::Value;

use super::{cli_command, workdir};

fn cli(args: &[&str]) -> Output {
    // A settings folder without saved settings keeps the machine's desktop settings out of the tests
    let no_settings = std::env::temp_dir().join(format!("tc-cli-no-settings-{}", std::process::id()));
    cli_command().args(args).env("TEXTURECRAFT_DATA_DIR", no_settings).output().unwrap()
}

fn ok(args: &[&str]) -> String {
    let o = cli(args);
    assert!(o.status.success(), "{args:?} failed: {}", String::from_utf8_lossy(&o.stderr));
    String::from_utf8(o.stdout).unwrap()
}

fn json(args: &[&str]) -> Value {
    serde_json::from_str(&ok(args)).unwrap()
}

fn p(path: &Path) -> &str {
    path.to_str().unwrap()
}

#[test]
fn version_and_usage_errors() {
    let v = ok(&["--version"]);
    assert!(v.starts_with("texturecraft-cli "), "{v}");
    assert_eq!(v.lines().count(), 1);
    assert!(ok(&["--help"]).contains("Usage: texturecraft-cli [OPTIONS] <COMMAND>"));
    assert_eq!(cli(&[]).status.code(), Some(2));
    assert_eq!(cli(&["frobnicate"]).status.code(), Some(2));
    assert_eq!(cli(&["info", "--bogus"]).status.code(), Some(2));
    let o = cli(&["info", "does/not/exist.tcraft"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&o.stderr).contains("error"));
    assert_eq!(cli(&["run", "builtin:nope", "layer.add.fill"]).status.code(), Some(1));
    assert_eq!(cli(&["run", "builtin:cube", "layer.add.fill", "{not json"]).status.code(), Some(2));
    assert_eq!(cli(&["render", "builtin:cube", "x.png", "--size", "big"]).status.code(), Some(2));
}

#[test]
fn new_info_run_bake_export_batch() {
    let d = workdir("process-flow");
    let a = d.join("a.tcraft");
    ok(&["new", "builtin:cube", p(&a), "--resolution", "128"]);
    let info = json(&["info", p(&a)]);
    assert_eq!(info["kind"], "project");
    assert_eq!(info["textureSets"][0]["resolution"], 128);
    assert!(info["mesh"]["triangles"].as_u64().unwrap() >= 12);

    let b = d.join("b.tcraft");
    let r = json(&["run", p(&a), "layer.add.fill", r#"{"color":[1,0,0],"roughness":0.3}"#, "-o", p(&b)]);
    assert!(r["layer"].is_u64(), "{r}");
    assert_eq!(json(&["info", p(&b)])["layers"][0]["kind"], "fill");

    ok(&["bake", p(&b), "--resolution", "128", "--maps", "ambientOcclusion,curvature", "--in-place"]);
    let maps = json(&["info", p(&b)])["textureSets"][0]["baked"]["maps"].clone();
    assert_eq!(maps.as_array().unwrap().len(), 2, "{maps}");

    let tex = d.join("tex");
    let files = ok(&["export", p(&b), p(&tex), "--preset", "glTF PBR Metal Roughness", "--size", "128"]);
    assert!(files.lines().count() >= 3, "{files}");
    for f in files.lines() {
        assert!(Path::new(f).is_file(), "{f}");
    }

    let script = d.join("script.json");
    let c = d.join("c.tcraft");
    let body = serde_json::json!({"open": p(&b), "steps": [{"id": "layer.add.paint", "params": {"name": "Scripted"}}], "save": p(&c)});
    std::fs::write(&script, body.to_string()).unwrap();
    assert_eq!(json(&["batch", p(&script)])["completed"], 1);
    assert_eq!(json(&["info", p(&c)])["layers"][0]["name"], "Scripted");
    std::fs::write(&script, r#"[{"id":"layer.add.paint"},{"id":"no.such"}]"#).unwrap();
    assert_eq!(cli(&["batch", p(&script)]).status.code(), Some(1));
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn batch_rejects_non_string_paths() {
    let directory = workdir("process-batch-paths");
    let script = directory.join("script.json");
    let unexpected_project = directory.join("unexpected.tcraft");
    let invalid_open = serde_json::json!({"steps": [], "open": false, "save": p(&unexpected_project)});
    let invalid_save = serde_json::json!({
        "open": "builtin:cube",
        "save": [p(&unexpected_project)],
        "steps": [{"id": "file.saveCopy", "params": {"path": p(&unexpected_project)}}]
    });

    for (body, field) in [(invalid_open, "open"), (invalid_save, "save")] {
        std::fs::write(&script, body.to_string()).unwrap();
        let output = cli(&["batch", p(&script)]);

        let error = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(1), "{field}: {error}");
        assert!(error.contains(&format!("`{field}` field must be a string")), "{error}");
        assert!(output.stdout.is_empty());
        assert!(!unexpected_project.exists());
    }

    std::fs::write(&script, r#"{"steps":[],"open":null,"save":null}"#).unwrap();
    let reply = json(&["batch", p(&script)]);

    assert_eq!(reply["completed"], 0);
    assert!(reply["failed"].is_null());

    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn info_on_a_mesh_reports_uvs() {
    let d = workdir("process-mesh");
    let obj = d.join("quad.obj");
    std::fs::write(&obj, "v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nusemtl Paint\nf 1/1 2/2 3/3 4/4\n").unwrap();
    let info = json(&["info", p(&obj)]);
    assert_eq!(info["kind"], "mesh");
    assert_eq!(info["triangles"], 2);
    assert_eq!(info["materials"][0], "Paint");
    assert_eq!(info["uv"]["uvsGenerated"], false);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn serve_takes_the_automation_root_spelling_too() {
    use std::io::Write as _;
    let d = workdir("process-automation-root");
    let mut child = cli_command()
        .args(["serve", "--automation-write-root", p(&d)])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(b"{\"id\":1,\"method\":\"project.save\",\"params\":{\"path\":\"a.tcraft\"}}\n").unwrap();
    let out = child.wait_with_output().unwrap();
    let reply: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(reply["ok"], true, "{reply}");
    assert!(d.join("a.tcraft").is_file());
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn info_on_a_builtin_mesh() {
    let info = json(&["info", "builtin:cube"]);
    assert_eq!(info["kind"], "mesh");
    assert_eq!(info["file"], "builtin:cube");
    assert_eq!(info["triangles"], 1728);
    assert_eq!(info["uv"]["uvsGenerated"], false);
    assert_eq!(cli(&["info", "builtin:bogus"]).status.code(), Some(1));
}

#[test]
fn render_writes_a_png() {
    let d = workdir("process-render");
    let out = d.join("ball.png");
    let o = cli(&["render", "builtin:material_ball", p(&out), "--size", "160x120", "--yaw", "30"]);
    if !o.status.success() {
        let err = String::from_utf8_lossy(&o.stderr);
        assert!(err.contains("cannot render"), "{err}");
        eprintln!("skipping: {err}");
        return;
    }

    let img = image::open(&out).unwrap();
    assert_eq!((img.width(), img.height()), (160, 120));
    let _ = std::fs::remove_dir_all(&d);
}

/// Without a GPU, the viewport render's error says what still works, and that does work. A backend
/// this platform lacks stands in for a machine without a GPU: the CLI's wgpu instance reads
/// `WGPU_BACKEND`.
#[test]
fn render_without_a_gpu_points_to_path_tracing() {
    let d = workdir("process-no-gpu");
    let out = d.join("cube.png");
    let absent = if cfg!(target_os = "macos") { "dx12" } else { "metal" };
    let render = |extra: &[&str]| {
        cli_command()
            .env("WGPU_BACKEND", absent)
            .env_remove("WGPU_ADAPTER_NAME")
            .env_remove("WGPU_POWER_PREF")
            .args(["render", "builtin:cube", p(&out), "--size", "64x64"])
            .args(extra)
            .output()
            .unwrap()
    };
    let o = render(&[]);
    let err = String::from_utf8_lossy(&o.stderr);
    assert_eq!(o.status.code(), Some(1), "{err}");
    assert!(err.contains("cannot render") && err.contains("path tracing (`samples`) needs no GPU"), "{err}");
    let o = render(&["--samples", "2"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(image::open(&out).unwrap().width(), 64);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn path_traced_render_needs_no_gpu() {
    let d = workdir("process-trace");
    let out = d.join("ball.png");
    // On the GPU where it has compute shaders, then forced onto the CPU.
    for extra in [None, Some("--cpu")] {
        let mut args = vec!["render", "builtin:material_ball", p(&out), "--size", "96x64", "--samples", "4"];
        args.extend(extra);
        ok(&args);
        let img = image::open(&out).unwrap().to_rgb8();
        assert_eq!(img.dimensions(), (96, 64));
        // The lit ball in the middle is brighter than the dark backdrop corner.
        let lum = |x, y| img.get_pixel(x, y).0.iter().map(|v| *v as u32).sum::<u32>();
        assert!(lum(48, 28) > lum(1, 1) + 60);
    }
    // --camera looks through a camera saved in the project; an unknown name is an error.
    let proj = d.join("cams.tcraft");
    ok(&["run", "builtin:cube", "camera.set", r#"{"yaw": 80, "distance": 9}"#, "-o", p(&proj)]);
    ok(&["run", p(&proj), "camera.add", r#"{"name": "Side"}"#, "-o", p(&proj), "--in-place"]);
    ok(&["render", p(&proj), p(&out), "--size", "48x32", "--camera", "Side", "--samples", "2", "--cpu"]);
    assert_eq!(cli(&["render", p(&proj), p(&out), "--camera", "Nope", "--samples", "2", "--cpu"]).status.code(), Some(1));
    assert_eq!(cli(&["render", "builtin:cube", p(&out), "--samples", "0"]).status.code(), Some(2));
    assert_eq!(cli(&["render", "builtin:cube", p(&out), "--samples", "4", "--view", "2d"]).status.code(), Some(1));
    let _ = std::fs::remove_dir_all(&d);
}
