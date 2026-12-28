use serde_json::json;

use crate::capability::{
    APP_ALIAS_NAMESPACE, CapabilityError, CapabilityExposure, CapabilityFilter, CapabilityProvider,
    CapabilityRegistry, CapabilityRisk, CapabilitySpec, CommandRisk, ExecutionMode,
    InvocationActor, InvocationContext, capability_namespace, capability_verb, is_app_alias_name,
    is_valid_capability_name, normalize_legacy_command_name, to_mcp_tool_name,
    try_to_mcp_tool_name, validate_capability_name,
};
use crate::control_plane_types::ControlCommandSpec;

struct DemoProvider {
    id: &'static str,
    specs: Vec<CapabilitySpec>,
}

impl CapabilityProvider for DemoProvider {
    fn provider_id(&self) -> &str {
        self.id
    }

    fn specs(&self) -> Vec<CapabilitySpec> {
        self.specs.clone()
    }
}

fn empty_object_schema() -> serde_json::Value {
    json!({
        "type": "object",
        "properties": {},
        "additionalProperties": false
    })
}

#[test]
fn capability_name_validation_accepts_two_and_multi_segment_snake_case() {
    for valid in [
        "app.inspect",
        "capture.open_file",
        "app.control.inspect",
        "scene_2d.layer_01.set_opacity",
        "workspace.tab.close_all",
    ] {
        assert!(is_valid_capability_name(valid), "expected valid: {valid}");
        assert!(validate_capability_name(valid).is_ok());
    }

    assert_eq!(capability_namespace("capture.open_file"), Some("capture"));
    assert_eq!(capability_verb("capture.open_file"), Some("open_file"));
    assert_eq!(capability_namespace("app.control.inspect"), Some("app"));
    assert_eq!(
        capability_verb("app.control.inspect"),
        Some("control.inspect")
    );
    assert!(is_app_alias_name("app.open_project"));
    assert!(!is_app_alias_name("project.open"));
}

#[test]
fn capability_name_validation_rejects_invalid_names() {
    for invalid in [
        "",
        "single",
        ".leading_dot",
        "trailing_dot.",
        "double..dot",
        "App.inspect",
        "app.Inspect",
        "1app.inspect",
        "app.1inspect",
        "_app.inspect",
        "app._inspect",
        "app.open-file",
        "app.open file",
        "app.打开",
    ] {
        assert!(
            !is_valid_capability_name(invalid),
            "expected invalid: {invalid}"
        );
        let err = validate_capability_name(invalid).expect_err("must reject invalid name");
        assert_eq!(err.code(), "invalid_input");
        assert_eq!(err.json_rpc_code(), -32602);
    }
}

#[test]
fn mcp_tool_name_mapping_is_deterministic() {
    assert_eq!(to_mcp_tool_name("capture.open_file"), "capture_open_file");
    assert_eq!(
        try_to_mcp_tool_name("app.control.inspect").expect("valid"),
        "app_control_inspect"
    );
    assert!(try_to_mcp_tool_name("Invalid.Name").is_err());
    assert_eq!(
        normalize_legacy_command_name("reload_scene"),
        format!("{APP_ALIAS_NAMESPACE}.reload_scene")
    );
    assert_eq!(
        normalize_legacy_command_name("scene.reload"),
        "scene.reload"
    );
}

#[test]
fn registry_rejects_duplicate_and_mcp_colliding_names() {
    let mut registry = CapabilityRegistry::new();

    let first = CapabilitySpec::new(
        "a.b_c",
        "First capability",
        CapabilityRisk::ReadOnly,
        empty_object_schema(),
    )
    .expect("valid spec");
    registry.register(first).expect("first registration ok");

    let dup = CapabilitySpec::new(
        "a.b_c",
        "Duplicate capability",
        CapabilityRisk::ReadOnly,
        empty_object_schema(),
    )
    .expect("valid spec");
    let dup_err = registry.register(dup).expect_err("duplicate must fail");
    assert_eq!(dup_err.code(), "invalid_input");

    let colliding = CapabilitySpec::new(
        "a_b.c",
        "Colliding MCP name",
        CapabilityRisk::Mutating,
        empty_object_schema(),
    )
    .expect("valid spec");
    let collision_err = registry
        .register(colliding)
        .expect_err("MCP collision must fail");
    assert_eq!(collision_err.code(), "invalid_input");
    match collision_err {
        CapabilityError::InvalidInput {
            details: Some(details),
            ..
        } => {
            assert_eq!(details["kind"], "mcp_name_collision");
            assert_eq!(details["mcp_name"], "a_b_c");
            assert_eq!(details["existing"], "a.b_c");
        }
        other => panic!("unexpected error variant: {other:?}"),
    }

    assert_eq!(registry.len(), 1);
}

#[test]
fn registry_supports_app_aliases_and_mcp_lookup() {
    let mut registry = CapabilityRegistry::new();

    let spec = CapabilitySpec::new(
        "project.open",
        "Open project workspace",
        CapabilityRisk::Mutating,
        empty_object_schema(),
    )
    .expect("valid spec")
    .with_alias("app.open_project")
    .expect("valid alias");

    registry.register(spec).expect("register ok");
    registry
        .register_alias("app.legacy_open", "project.open")
        .expect("register alias ok");

    assert_eq!(registry.resolve_name("project.open"), Some("project.open"));
    assert_eq!(
        registry.resolve_name("app.open_project"),
        Some("project.open")
    );
    assert_eq!(
        registry.resolve_name("app.legacy_open"),
        Some("project.open")
    );
    assert_eq!(
        registry.resolve_mcp_tool_name("project_open"),
        Some("project.open")
    );
    assert_eq!(
        registry.resolve_mcp_tool_name("app_open_project"),
        Some("project.open")
    );
    assert_eq!(
        registry
            .get_by_mcp_name("app_legacy_open")
            .expect("found by mcp alias")
            .name,
        "project.open"
    );

    let err = registry
        .register_alias("app_legacy.open", "project.open")
        .expect_err("alias MCP collision must fail");
    assert_eq!(err.code(), "invalid_input");

    let missing_err = registry
        .require("project.does_not_exist")
        .expect_err("missing capability must return NotFound");
    assert_eq!(missing_err.code(), "not_found");
    assert_eq!(missing_err.json_rpc_code(), -32601);
}

#[test]
fn registry_filters_by_namespace_group_risk_mode_and_exposure() {
    let mut registry = CapabilityRegistry::new();

    let inspect = CapabilitySpec::new(
        "app.inspect",
        "Inspect active window",
        CommandRisk::ReadOnly,
        empty_object_schema(),
    )
    .expect("valid")
    .with_group("diagnostics");

    let export = CapabilitySpec::new(
        "capture.export_video",
        "Export timeline to video",
        CommandRisk::Mutating,
        empty_object_schema(),
    )
    .expect("valid")
    .with_group("export")
    .with_execution_mode(ExecutionMode::AsyncJob)
    .with_exposure(CapabilityExposure {
        mcp: true,
        cli: true,
        palette: false,
        host_ipc: true,
    });

    let purge = CapabilitySpec::new(
        "capture.purge_cache",
        "Delete cached frames",
        CommandRisk::Destructive,
        empty_object_schema(),
    )
    .expect("valid")
    .with_group("maintenance")
    .with_exposure(CapabilityExposure {
        mcp: false,
        cli: true,
        palette: false,
        host_ipc: false,
    });

    registry.register(inspect).expect("ok");
    registry.register(export).expect("ok");
    registry.register(purge).expect("ok");

    assert_eq!(registry.by_namespace("capture").len(), 2);
    assert_eq!(registry.by_risk(CapabilityRisk::Destructive).len(), 1);

    let async_mcp = registry.filter(CapabilityFilter {
        execution_mode: Some(ExecutionMode::AsyncJob),
        mcp_only: true,
        ..CapabilityFilter::default()
    });
    assert_eq!(async_mcp.len(), 1);
    assert_eq!(async_mcp[0].name, "capture.export_video");

    let mcp_entries = registry.mcp_tool_entries();
    assert_eq!(mcp_entries.len(), 2);
    assert!(
        mcp_entries
            .iter()
            .all(|(name, _)| name != "capture_purge_cache")
    );
}

#[test]
fn capability_error_serialization_and_metadata_codes() {
    let cases = [
        (
            CapabilityError::revision_conflict("stale revision", Some(3), Some(4)),
            "revision_conflict",
            -32009,
            true,
        ),
        (
            CapabilityError::busy("job queue full", Some(250)),
            "busy",
            -32029,
            true,
        ),
        (
            CapabilityError::not_found("missing", Some("app.none".to_owned())),
            "not_found",
            -32601,
            false,
        ),
        (
            CapabilityError::invalid_input("bad arg"),
            "invalid_input",
            -32602,
            false,
        ),
        (
            CapabilityError::permission_denied("needs approval", Some(CapabilityRisk::Destructive)),
            "permission_denied",
            -32001,
            false,
        ),
        (
            CapabilityError::internal("unexpected failure"),
            "internal",
            -32603,
            false,
        ),
    ];

    for (err, expected_code, expected_rpc, expected_retryable) in cases {
        assert_eq!(err.code(), expected_code);
        assert_eq!(err.json_rpc_code(), expected_rpc);
        assert_eq!(err.is_retryable(), expected_retryable);

        let value = serde_json::to_value(&err).expect("serialize error");
        assert_eq!(value["code"], expected_code);

        let roundtrip: CapabilityError = serde_json::from_value(value).expect("deserialize error");
        assert_eq!(roundtrip, err);
    }
}

#[test]
fn invocation_context_metadata_and_expected_revision_accessors() {
    let ctx = InvocationContext::new(InvocationActor::Agent, "req-001")
        .with_expected_revision(42)
        .with_metadata("trace_id", json!("trace-abc"));

    assert_eq!(ctx.actor, InvocationActor::Agent);
    assert_eq!(ctx.actor.as_str(), "agent");
    assert_eq!(ctx.request_id, "req-001");
    assert_eq!(ctx.expected_revision(), Some(42));
    assert_eq!(ctx.metadata_value("trace_id"), Some(&json!("trace-abc")));

    let meta_ctx = InvocationContext::new(InvocationActor::ParentApp, "req-002")
        .with_metadata("expected_revision", json!(7));
    assert_eq!(meta_ctx.expected_revision(), Some(7));

    let serialized = serde_json::to_value(&ctx).expect("serialize context");
    assert_eq!(serialized["actor"], "agent");
    assert_eq!(serialized["requestId"], "req-001");
    assert_eq!(serialized["expectedRevision"], 42);
    let roundtrip: InvocationContext =
        serde_json::from_value(serialized).expect("deserialize context");
    assert_eq!(roundtrip, ctx);
}

#[test]
fn control_command_spec_lossless_conversion() {
    let legacy = ControlCommandSpec {
        name: "reload_scene".to_owned(),
        description: "Reload active scene".to_owned(),
        risk: CommandRisk::Mutating,
        params_schema: json!({
            "type": "object",
            "properties": {
                "force": { "type": "boolean" }
            }
        }),
    };

    let spec = CapabilitySpec::try_from(legacy.clone()).expect("convert legacy command");
    assert_eq!(spec.name, "app.reload_scene");
    assert_eq!(spec.description, legacy.description);
    assert_eq!(spec.risk, legacy.risk);
    assert_eq!(spec.input_schema, legacy.params_schema);
    assert_eq!(spec.execution_mode, ExecutionMode::Sync);

    let back = spec.to_control_command_spec();
    assert_eq!(back.name, "app.reload_scene");
    assert_eq!(back.params_schema, legacy.params_schema);
}

#[test]
fn provider_registration_is_atomic_and_rejects_duplicate_providers() {
    let mut registry = CapabilityRegistry::new();

    let good_provider = DemoProvider {
        id: "core-provider",
        specs: vec![
            CapabilitySpec::new(
                "core.ping",
                "Ping service",
                CapabilityRisk::ReadOnly,
                empty_object_schema(),
            )
            .expect("valid"),
        ],
    };
    registry
        .register_provider(&good_provider)
        .expect("register provider ok");
    assert_eq!(registry.len(), 1);
    assert_eq!(registry.provider_ids(), vec!["core-provider"]);

    let dup_provider_err = registry
        .register_provider(&good_provider)
        .expect_err("duplicate provider must fail");
    assert_eq!(dup_provider_err.code(), "invalid_input");

    let failing_provider = DemoProvider {
        id: "partial-provider",
        specs: vec![
            CapabilitySpec::new(
                "partial.first",
                "Valid first capability",
                CapabilityRisk::ReadOnly,
                empty_object_schema(),
            )
            .expect("valid"),
            CapabilitySpec::new(
                "core.ping",
                "Collides with existing capability",
                CapabilityRisk::ReadOnly,
                empty_object_schema(),
            )
            .expect("valid"),
        ],
    };
    let err = registry
        .register_provider(&failing_provider)
        .expect_err("colliding provider must roll back atomically");
    assert_eq!(err.code(), "invalid_input");
    assert_eq!(registry.len(), 1);
    assert!(!registry.contains("partial.first"));
    assert_eq!(registry.provider_ids(), vec!["core-provider"]);
}
