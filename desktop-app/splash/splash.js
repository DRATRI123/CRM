// The desktop app (src/main.rs) calls window.ledger(state) as the services start.
// state: { phase: "starting" | "stopping" | "failed" | "stopped", status: string, details?: string }
window.ledger = function (state) {
  const failed = state.phase === "failed" || state.phase === "stopped";
  document.getElementById("title").textContent = {
    starting: "Starting Ledger CRM",
    stopping: "Stopping Ledger CRM",
    failed: "Ledger CRM could not start",
    stopped: "Ledger CRM has stopped",
  }[state.phase] || "Ledger CRM";
  document.getElementById("status").textContent = state.status || "";
  document.getElementById("spinner").hidden = failed;
  document.getElementById("hint").hidden = state.phase !== "starting";
  document.getElementById("problem").hidden = !failed;
  document.getElementById("details").textContent = state.details || "";
  document.querySelector('#problem a[href="ledger-action://retry"]').textContent =
    state.phase === "stopped" ? "Start again" : "Try again";
};
