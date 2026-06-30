use axum::{
    extract::{Path, State},
    http::StatusCode,
    response::Json,
    routing::{delete, get, post},
    Router,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    fs,
    sync::{Arc, Mutex},
};
use tokio::process::Command;
use tower_http::services::ServeDir;
use uuid::Uuid;

type SharedState = Arc<AppState>;

struct AppState {
    vms: Mutex<HashMap<String, VmInfo>>,
    vfio_enabled: Mutex<bool>,
}

#[derive(Serialize, Clone)]
struct VmInfo {
    id: String,
    name: String,
    cpu_cores: u32,
    ram_mb: u64,
    disk_path: String,
}

#[derive(Deserialize)]
struct VmRequest {
    name: String,
    cpu_cores: u32,
    ram_mb: u64,
    disk_path: String,
}

#[derive(Serialize)]
struct NodeStatus {
    cpu_count: usize,
    ram_total_mb: u64,
    ram_used_mb: u64,
    kvm_available: bool,
    uptime_secs: u64,
    vm_count: usize,
}

#[derive(Serialize)]
struct IommuStatus {
    vtx_or_svm: bool,
    iommu_groups_present: bool,
    cmdline_enabled: bool,
    fully_ready: bool,
}

#[derive(Serialize)]
struct VfioStatus {
    enabled: bool,
}

#[derive(Serialize)]
struct ApiError {
    error: String,
}

fn err(code: StatusCode, msg: impl Into<String>) -> (StatusCode, Json<ApiError>) {
    (code, Json(ApiError { error: msg.into() }))
}

// GET /api/node
async fn node_status(State(state): State<SharedState>) -> Json<NodeStatus> {
    let cpu_count = fs::read_to_string("/proc/cpuinfo")
        .unwrap_or_default()
        .lines()
        .filter(|l| l.starts_with("processor"))
        .count()
        .max(1);

    let meminfo = fs::read_to_string("/proc/meminfo").unwrap_or_default();
    let parse_kb = |key: &str| -> u64 {
        meminfo
            .lines()
            .find(|l| l.starts_with(key))
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|v| v.parse().ok())
            .unwrap_or(0)
    };
    let ram_total_mb = parse_kb("MemTotal:") / 1024;
    let ram_avail_mb = parse_kb("MemAvailable:") / 1024;
    let ram_used_mb = ram_total_mb.saturating_sub(ram_avail_mb);

    let kvm_available = std::path::Path::new("/dev/kvm").exists();

    let uptime_secs = fs::read_to_string("/proc/uptime")
        .unwrap_or_default()
        .split_whitespace()
        .next()
        .and_then(|s| s.parse::<f64>().ok())
        .unwrap_or(0.0) as u64;

    let vm_count = state.vms.lock().unwrap().len();

    Json(NodeStatus {
        cpu_count,
        ram_total_mb,
        ram_used_mb,
        kvm_available,
        uptime_secs,
        vm_count,
    })
}

// GET /api/vms
async fn list_vms(State(state): State<SharedState>) -> Json<Vec<VmInfo>> {
    Json(state.vms.lock().unwrap().values().cloned().collect())
}

// POST /api/vms
async fn create_vm(
    State(state): State<SharedState>,
    Json(req): Json<VmRequest>,
) -> Result<Json<VmInfo>, (StatusCode, Json<ApiError>)> {
    if req.cpu_cores == 0 || req.ram_mb == 0 || req.disk_path.is_empty() {
        return Err(err(StatusCode::BAD_REQUEST, "cpu_cores, ram_mb, and disk_path are required"));
    }

    let id = Uuid::new_v4().to_string();
    let api_socket = format!("/run/smechvisord/vm-{}.sock", id);

    // Launch cloud-hypervisor directly against /dev/kvm.
    // --disk direct=on uses io_uring O_DIRECT for raw block I/O.
    // --gpu binds VirtIO device ID 16 to the vhost-user-gpu Unix socket.
    Command::new("cloud-hypervisor")
        .args([
            "--cpus",    &format!("boot={}", req.cpu_cores),
            "--memory",  &format!("size={}M", req.ram_mb),
            "--disk",    &format!("path={},direct=on", req.disk_path),
            "--api-socket", &api_socket,
            "--gpu",     "socket=/run/smechvisord/vhost-user-gpu.sock,id=gpu0",
            "--serial",  "tty",
            "--console", "off",
        ])
        .spawn()
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, format!("cloud-hypervisor spawn failed: {e}")))?;

    let info = VmInfo {
        id: id.clone(),
        name: req.name,
        cpu_cores: req.cpu_cores,
        ram_mb: req.ram_mb,
        disk_path: req.disk_path,
    };

    state.vms.lock().unwrap().insert(id, info.clone());
    Ok(Json(info))
}

// DELETE /api/vms/:id
async fn stop_vm(
    State(state): State<SharedState>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<ApiError>)> {
    let socket = format!("/run/smechvisord/vm-{}.sock", id);

    // Graceful shutdown via cloud-hypervisor REST API socket
    Command::new("curl")
        .args([
            "--unix-socket", &socket,
            "-s", "-X", "PUT",
            "http://localhost/api/v1/vm.shutdown",
        ])
        .spawn()
        .ok();

    state.vms.lock().unwrap().remove(&id)
        .ok_or_else(|| err(StatusCode::NOT_FOUND, format!("VM {id} not found")))?;

    Ok(Json(serde_json::json!({ "status": "stopped", "id": id })))
}

// GET /api/iommu
async fn iommu_status() -> Json<IommuStatus> {
    let cpuinfo = fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
    // vmx = Intel VT-x, svm = AMD-V
    let vtx_or_svm = cpuinfo.split_whitespace().any(|w| w == "vmx" || w == "svm");

    let iommu_groups_present = fs::read_dir("/sys/kernel/iommu_groups")
        .map(|mut d| d.next().is_some())
        .unwrap_or(false);

    let cmdline = fs::read_to_string("/proc/cmdline").unwrap_or_default();
    let cmdline_enabled = cmdline.contains("intel_iommu=on")
        || cmdline.contains("amd_iommu=on")
        || cmdline.contains("iommu=pt");

    let fully_ready = vtx_or_svm && iommu_groups_present && cmdline_enabled;

    Json(IommuStatus {
        vtx_or_svm,
        iommu_groups_present,
        cmdline_enabled,
        fully_ready,
    })
}

// POST /api/reboot-uefi
async fn reboot_uefi() -> Result<Json<serde_json::Value>, (StatusCode, Json<ApiError>)> {
    // Write OsIndications EFI variable to request firmware setup UI on next boot.
    // Layout: [u32 LE attributes: NV|BS|RT=0x7][u64 LE value: BOOT_TO_FW_UI=0x1]
    let payload: [u8; 12] = [
        0x07, 0x00, 0x00, 0x00,
        0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    ];
    let osi = "/sys/firmware/efi/efivars/OsIndications-8be4df61-93ca-11d2-aa0d-00e098032b8c";

    fs::write(osi, &payload)
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, format!("EFI OsIndications write failed: {e}")))?;

    Command::new("reboot")
        .spawn()
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, format!("reboot failed: {e}")))?;

    Ok(Json(serde_json::json!({ "status": "rebooting_to_firmware" })))
}

// GET /api/vfio
async fn get_vfio(State(state): State<SharedState>) -> Json<VfioStatus> {
    Json(VfioStatus { enabled: *state.vfio_enabled.lock().unwrap() })
}

// POST /api/vfio
async fn toggle_vfio(
    State(state): State<SharedState>,
) -> Result<Json<VfioStatus>, (StatusCode, Json<ApiError>)> {
    // Gate the toggle: IOMMU must be fully active before enabling VFIO passthrough.
    let cpuinfo = fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
    let vtx_or_svm = cpuinfo.split_whitespace().any(|w| w == "vmx" || w == "svm");
    let iommu_groups_present = fs::read_dir("/sys/kernel/iommu_groups")
        .map(|mut d| d.next().is_some())
        .unwrap_or(false);
    let cmdline = fs::read_to_string("/proc/cmdline").unwrap_or_default();
    let cmdline_enabled = cmdline.contains("intel_iommu=on")
        || cmdline.contains("amd_iommu=on")
        || cmdline.contains("iommu=pt");

    if !vtx_or_svm || !iommu_groups_present || !cmdline_enabled {
        return Err(err(
            StatusCode::PRECONDITION_FAILED,
            "IOMMU is not active. Add intel_iommu=on or amd_iommu=on to the kernel command line and reboot.",
        ));
    }

    let mut enabled = state.vfio_enabled.lock().unwrap();
    *enabled = !*enabled;

    if *enabled {
        Command::new("modprobe").arg("vfio-pci").spawn().ok();
    } else {
        Command::new("modprobe").args(["-r", "vfio-pci"]).spawn().ok();
    }

    Ok(Json(VfioStatus { enabled: *enabled }))
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt::init();
    fs::create_dir_all("/run/smechvisord").expect("cannot create /run/smechvisord");

    let state = Arc::new(AppState {
        vms: Mutex::new(HashMap::new()),
        vfio_enabled: Mutex::new(false),
    });

    let web_dir = std::env::var("SMECHVISORD_WEB_DIR")
        .unwrap_or_else(|_| "/usr/share/smechvisord/web".into());
    let bind = std::env::var("SMECHVISORD_BIND")
        .unwrap_or_else(|_| "0.0.0.0:8080".into());

    let app = Router::new()
        .route("/api/node",        get(node_status))
        .route("/api/vms",         get(list_vms).post(create_vm))
        .route("/api/vms/:id",     delete(stop_vm))
        .route("/api/iommu",       get(iommu_status))
        .route("/api/reboot-uefi", post(reboot_uefi))
        .route("/api/vfio",        get(get_vfio).post(toggle_vfio))
        .nest_service("/", ServeDir::new(web_dir))
        .with_state(state);

    tracing::info!("smechvisord listening on {}", bind);
    let listener = tokio::net::TcpListener::bind(&bind).await.unwrap();
    axum::serve(listener, app).await.unwrap();
}
