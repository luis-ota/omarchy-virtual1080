-- Keep the layout consistent during reload, before the Rust event listener runs.
local M = {}

function M.configure(options)
  local state = os.getenv("XDG_STATE_HOME") or (os.getenv("HOME") .. "/.local/state")
  local enabled = io.open(state .. "/monitor-1080/enabled", "r")
  if not enabled then return end
  enabled:close()

  local source = hl.get_monitor("VIRTUAL1080")
  local acer = hl.get_monitor("HDMI-A-1")
  if not source or not acer or not (acer.description or ""):match("^Acer Technologies Acer G185HV") then return end

  local left = options and options.external_left
  hl.monitor({ output = "HDMI-A-1", mode = "1366x768@59.79", position = "auto", scale = 1, mirror = "VIRTUAL1080" })
  hl.monitor({ output = "eDP-1", mode = "preferred", position = left and "1920x0" or "0x0", scale = 1, mirror = "" })
  hl.monitor({ output = "VIRTUAL1080", mode = "1920x1080@60", position = left and "0x0" or "1920x0", scale = 1 })
end

return M
