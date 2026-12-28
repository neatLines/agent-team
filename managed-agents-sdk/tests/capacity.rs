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

#[test]
fn burst_limits_must_cover_requests() {
    let req = Capacity::new(1000, 2048).unwrap();
    assert!(req.with_limits(999, 6144).is_err());
    assert!(req.with_limits(4000, 2047).is_err());
    let burst = req.with_limits(4000, 6144).unwrap();
    assert_ne!(req, burst);
    let value = serde_json::to_value(burst).unwrap();
    assert_eq!(
        value,
        serde_json::json!({"cpu":1000,"memory":2048,"cpu_limit":4000,"mem_limit":6144})
    );
    assert_eq!(serde_json::from_value::<Capacity>(value).unwrap(), burst);
}
