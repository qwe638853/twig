use std::process::Command;

#[test]
fn tree_refuses_to_start_outside_rex() {
    let out = Command::new(env!("CARGO_BIN_EXE_twig"))
        .arg("tree")
        .env_remove("REX_BLOCK")
        .output()
        .expect("run twig");

    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("needs Rex"), "stderr was: {stderr}");
}
