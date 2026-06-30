"use strict";

// ── View routing ─────────────────────────────────────────────────────────────

var VIEW_TITLES = {
  overview:  "Node Overview",
  provision: "Provision VM",
  settings:  "HW Settings",
};

document.querySelectorAll(".nav-item[data-view]").forEach(function (btn) {
  btn.addEventListener("click", function () {
    switchView(btn.dataset.view);
  });
});

function switchView(name) {
  document.querySelectorAll(".nav-item").forEach(function (b) {
    b.classList.toggle("active", b.dataset.view === name);
  });
  document.querySelectorAll(".view").forEach(function (v) {
    v.classList.toggle("active", v.id === "view-" + name);
  });
  document.getElementById("topbar-title").textContent = VIEW_TITLES[name] || name;

  if (name === "settings") loadIommuStatus();
  if (name === "overview") { refreshNode(); refreshVms(); }
}

// ── API helpers ───────────────────────────────────────────────────────────────

async function api(method, path, body) {
  var opts = { method: method, headers: { "Content-Type": "application/json" } };
  if (body !== undefined) opts.body = JSON.stringify(body);
  var res = await fetch(path, opts);
  var data = await res.json().catch(function () { return {}; });
  return { ok: res.ok, status: res.status, data: data };
}

// ── Node overview ─────────────────────────────────────────────────────────────

async function refreshNode() {
  var r = await api("GET", "/api/node");
  if (!r.ok) return;
  var d = r.data;

  document.getElementById("stat-cpu").textContent    = d.cpu_count;
  document.getElementById("stat-kvm").textContent    = d.kvm_available ? "Available" : "Unavailable";
  document.getElementById("stat-kvm").className      = "stat-value " + (d.kvm_available ? "text-green" : "text-red");
  document.getElementById("stat-vms").textContent    = d.vm_count;

  var totalGb = (d.ram_total_mb / 1024).toFixed(1);
  var usedGb  = (d.ram_used_mb  / 1024).toFixed(1);
  document.getElementById("stat-ram").textContent    = usedGb + " GB";
  document.getElementById("stat-ram-sub").textContent = "of " + totalGb + " GB";

  var pct = d.ram_total_mb > 0 ? (d.ram_used_mb / d.ram_total_mb * 100) : 0;
  var bar = document.getElementById("ram-bar");
  bar.style.width = pct.toFixed(1) + "%";
  bar.className   = "bar-fill " + (pct > 85 ? "red" : pct > 65 ? "amber" : "green");

  document.getElementById("stat-uptime").textContent = fmtUptime(d.uptime_secs);
}

function fmtUptime(secs) {
  if (secs < 60)   return secs + "s";
  if (secs < 3600) return Math.floor(secs / 60) + "m";
  var h = Math.floor(secs / 3600);
  var m = Math.floor((secs % 3600) / 60);
  return h + "h " + m + "m";
}

// ── VM table ──────────────────────────────────────────────────────────────────

async function refreshVms() {
  var r = await api("GET", "/api/vms");
  if (!r.ok) return;
  var vms = r.data;
  var tbody = document.getElementById("vm-table-body");

  if (!vms.length) {
    tbody.innerHTML = '<tr class="empty-row"><td colspan="6">No VMs running.</td></tr>';
    return;
  }

  tbody.innerHTML = vms.map(function (vm) {
    return [
      "<tr>",
      "<td><code>" + esc(vm.id.slice(0, 8)) + "…</code></td>",
      "<td>" + esc(vm.name) + "</td>",
      "<td>" + vm.cpu_cores + " core" + (vm.cpu_cores !== 1 ? "s" : "") + "</td>",
      "<td>" + vm.ram_mb + " MB</td>",
      "<td><code>" + esc(vm.disk_path) + "</code></td>",
      '<td><button class="btn btn-danger btn-sm" onclick="stopVm(\'' + esc(vm.id) + '\')">Stop</button></td>',
      "</tr>",
    ].join("");
  }).join("");
}

async function stopVm(id) {
  var r = await api("DELETE", "/api/vms/" + id);
  if (r.ok) refreshVms();
}

// ── VM provisioning ───────────────────────────────────────────────────────────

async function launchVm() {
  var name  = document.getElementById("vm-name").value.trim();
  var cpu   = parseInt(document.getElementById("vm-cpu").value, 10);
  var ram   = parseInt(document.getElementById("vm-ram").value, 10);
  var disk  = document.getElementById("vm-disk").value.trim();
  var out   = document.getElementById("provision-output");

  if (!name || !cpu || !ram || !disk) {
    showOutput(out, "fail", "All fields are required.");
    return;
  }

  showOutput(out, "", "Launching VM…");

  var r = await api("POST", "/api/vms", {
    name: name, cpu_cores: cpu, ram_mb: ram, disk_path: disk,
  });

  if (r.ok) {
    showOutput(out, "ok",
      "VM launched.\nID:   " + r.data.id + "\nName: " + r.data.name
    );
    refreshVms();
  } else {
    showOutput(out, "fail", "Error: " + (r.data.error || "unknown error"));
  }
}

function clearProvisionForm() {
  ["vm-name", "vm-cpu", "vm-ram", "vm-disk"].forEach(function (id) {
    document.getElementById(id).value = "";
  });
  var out = document.getElementById("provision-output");
  out.classList.remove("visible", "ok", "fail");
}

function showOutput(el, cls, text) {
  el.textContent = text;
  el.className   = "form-output visible " + cls;
}

// ── IOMMU / settings ──────────────────────────────────────────────────────────

async function loadIommuStatus() {
  var r = await api("GET", "/api/iommu");
  if (!r.ok) return;
  var d = r.data;

  setIommuRow("iommu-vtx",     d.vtx_or_svm,         "VT-x / AMD-V detected", "Not detected");
  setIommuRow("iommu-groups",  d.iommu_groups_present,"Groups present",         "No groups found");
  setIommuRow("iommu-cmdline", d.cmdline_enabled,     "Enabled in cmdline",     "Not in cmdline");
  setIommuRow("iommu-overall", d.fully_ready,         "Ready",                  "Not ready");

  // Sync VFIO toggle
  var vr = await api("GET", "/api/vfio");
  if (vr.ok) {
    document.getElementById("vfio-toggle").checked  = vr.data.enabled;
    document.getElementById("vfio-toggle").disabled = !d.fully_ready && !vr.data.enabled;
  }
}

function setIommuRow(id, ok, okText, failText) {
  var el = document.getElementById(id);
  if (ok) {
    el.innerHTML  = '<span class="badge badge-ok">' + okText + '</span>';
  } else {
    el.innerHTML  = '<span class="badge badge-err">' + failText + '</span>';
  }
}

async function handleVfioToggle(checkbox) {
  // Revert optimistic UI -- wait for server confirmation
  checkbox.checked = !checkbox.checked;

  var iommu = await api("GET", "/api/iommu");
  if (iommu.ok && !iommu.data.fully_ready) {
    openModal(buildIommuDetail(iommu.data));
    return;
  }

  var r = await api("POST", "/api/vfio");
  if (r.ok) {
    checkbox.checked = r.data.enabled;
  } else if (r.status === 412) {
    openModal(r.data.error || "IOMMU not active.");
  }
}

function buildIommuDetail(d) {
  var lines = [];
  if (!d.vtx_or_svm)         lines.push("• VT-x / AMD-V not detected in /proc/cpuinfo");
  if (!d.iommu_groups_present) lines.push("• No IOMMU groups in /sys/kernel/iommu_groups");
  if (!d.cmdline_enabled)    lines.push("• intel_iommu=on / amd_iommu=on not in /proc/cmdline");
  return lines.join("\n");
}

// ── Modal ─────────────────────────────────────────────────────────────────────

function openModal(detail) {
  document.getElementById("modal-detail").textContent = detail || "";
  document.getElementById("modal-backdrop").classList.add("open");
}

function closeModal() {
  document.getElementById("modal-backdrop").classList.remove("open");
}

async function rebootToUefi() {
  closeModal();
  await api("POST", "/api/reboot-uefi");
}

// Close modal on backdrop click
document.getElementById("modal-backdrop").addEventListener("click", function (e) {
  if (e.target === this) closeModal();
});

// ── Escape helper ─────────────────────────────────────────────────────────────

function esc(s) {
  return String(s)
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;");
}

// ── Boot ──────────────────────────────────────────────────────────────────────

refreshNode();
refreshVms();
setInterval(function () {
  var active = document.querySelector(".view.active");
  if (active && active.id === "view-overview") { refreshNode(); refreshVms(); }
}, 5000);
