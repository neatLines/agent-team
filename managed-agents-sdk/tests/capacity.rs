use managed_agents_sdk::{Capacity, sessions::RuntimeConfig};
#[test]
fn session_capacity_is_explicit_and_positive() {
    let mut runtime = RuntimeConfig::default();
    assert_eq!(runtime.capacity, Capacity::default());
    assert!(Capacity::new(0, 6144).is_err());
    assert!(Capacity::new(4000, 0).is_err());
    runtime.capacity = Capacity::new(4000, 6144).unwrap();
    assert_eq!(
        serde_json::to_value(runtime.capacity).unwrap(),
        serde_json::json!({"cpu":4000,"memory":6144})
    );
}
