-- NIRUDAW perf comparison (tools/reaper-compare.sh): builds the same
-- heavy project as `nirudaw rtbench` in a new REAPER project, with the
-- same NIRUX CLAP plugins, starts recording and counts REAPER's own
-- xruns. Runs as __startup.lua in a private REAPER resource folder only;
-- never in the owner's. Settings come from bench-cfg.lua beside it.
local here = debug.getinfo(1, "S").source:match("@?(.*/)")
local cfg = dofile(here .. "bench-cfg.lua")
local status_path = cfg.dir .. "/reaper-status.txt"

local function status(line)
  local f = io.open(status_path, "a")
  if f then f:write(line .. "\n") f:close() end
end

-- Silent: the master fader at -inf and the master muted. REAPER still
-- runs every track, send and plugin (the fader is after them), but
-- nothing reaches the speakers: a benchmark must never be heard.
local master = reaper.GetMasterTrack(0)
reaper.SetMediaTrackInfo_Value(master, "D_VOL", 0)
reaper.SetMediaTrackInfo_Value(master, "B_MUTE", 1)
status("silent master " .. reaper.GetMediaTrackInfo_Value(master, "D_VOL"))

local function db(x) return 10 ^ (x / 20) end

local function new_track(name)
  local n = reaper.CountTracks(0)
  reaper.InsertTrackAtIndex(n, false)
  local t = reaper.GetTrack(0, n)
  reaper.GetSetMediaTrackInfo_String(t, "P_NAME", name, true)
  return t
end

local function fx(t, name)
  local i = reaper.TrackFX_AddByName(t, "CLAP: " .. name .. " (NIRUX)", false, -1)
  if i < 0 then status("missing " .. name) end
  return i
end

local function send(from, to, level_db)
  local i = reaper.CreateTrackSend(from, to)
  reaper.SetTrackSendInfo_Value(from, 0, i, "D_VOL", db(level_db))
end

local function bus(name, plugin)
  local t = new_track(name)
  fx(t, plugin)
  return t
end

reaper.PreventUIRefresh(1)
reaper.GetSetProjectInfo_String(0, "RECORD_PATH", cfg.dir .. "/rec", true)
local drums = bus("DRUMS", "NIRUCOMP")
local music = bus("MUSIC", "NIRUEQ")
local verb = bus("VERB", "NIRUVERB")
local delay = bus("DELAY", "NIRUDELAY")
for k = 0, cfg.armed - 1 do
  local t = new_track("IN " .. (k + 1))
  reaper.SetMediaTrackInfo_Value(t, "I_RECINPUT", k % cfg.inputs)
  reaper.SetMediaTrackInfo_Value(t, "I_RECMODE", 0)
  reaper.SetMediaTrackInfo_Value(t, "I_RECMON", 1)
  reaper.SetMediaTrackInfo_Value(t, "I_RECARM", 1)
  fx(t, (k % 2 == 0) and "NIRURIG" or "NIRUSTRIP")
  fx(t, "NIRUSTRIP")
  send(t, verb, -14)
end
local stems = cfg.stems
for k = 0, cfg.tracks - 1 do
  local t = new_track("PLAY " .. (k + 1))
  local stem = stems[(k % #stems) + 1]
  local item = reaper.AddMediaItemToTrack(t)
  local take = reaper.AddTakeToMediaItem(item)
  local src = reaper.PCM_Source_CreateFromFile(cfg.dir .. "/media/" .. stem .. ".wav")
  reaper.SetMediaItemTake_Source(take, src)
  reaper.SetMediaItemInfo_Value(item, "D_POSITION", 0)
  reaper.SetMediaItemInfo_Value(item, "D_LENGTH", cfg.length)
  reaper.SetMediaItemInfo_Value(item, "B_LOOPSRC", 1)
  reaper.SetMediaItemTakeInfo_Value(take, "D_VOL", db(-6))
  fx(t, "NIRUSTRIP")
  fx(t, "NIRUCOMP")
  if k % 4 == 3 then fx(t, "NIRUTAPE") end
  reaper.SetMediaTrackInfo_Value(t, "B_MAINSEND", 0)
  send(t, stem == "drums" and drums or music, 0)
  send(t, verb, -18)
  if k % 3 == 0 then send(t, delay, -20) end
end
reaper.PreventUIRefresh(-1)
reaper.UpdateArrange()
local plugins = 0
for i = 0, reaper.CountTracks(0) - 1 do
  plugins = plugins + reaper.TrackFX_GetCount(reaper.GetTrack(0, i))
end
status("built tracks " .. reaper.CountTracks(0) .. " plugins " .. plugins)

-- Record (transport: record), then count audio xruns as REAPER sees them.
reaper.Main_OnCommand(1013, 0)
local t0 = reaper.time_precise()
local last_a, last_m = nil, nil
local xa, xm = 0, 0
local next_report = t0
status("recording")
local function loop()
  local a, m = reaper.GetUnderrunTime()
  if last_a ~= nil and a ~= last_a then xa = xa + 1 end
  if last_m ~= nil and m ~= last_m then xm = xm + 1 end
  last_a, last_m = a, m
  local now = reaper.time_precise()
  if now >= next_report then
    local out = math.max(reaper.Track_GetPeakInfo(master, 0), reaper.Track_GetPeakInfo(master, 1))
    status(string.format("t %.2f audio_xruns %d media_xruns %d play %d out %.6f", now - t0, xa, xm,
      reaper.GetPlayState(), out))
    next_report = next_report + 0.5
  end
  reaper.defer(loop)
end
reaper.defer(loop)
