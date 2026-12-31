-- @description NIRUDRUMS: build multichannel tracks
-- @about
--   Select the track with NIRUDRUMS and run this script. It gives the
--   track 40 channels (NIRUDRUMS 2.0 has 20 stereo outputs), turns off the
--   plugin's "To Main" switches so nothing is heard twice, and builds a
--   folder "NIRUDRUMS Outputs" right below it with one track per mixer
--   channel (Kick, Kick Out, Snare, ... Percussion, Tom 5, Tom 6, Crushed,
--   Far), each receiving its
--   channel pair. The instrument track itself no longer sends to the
--   master (unless it is a folder with tracks of its own, which still
--   need it): the folder is the drum bus. The new folder goes below the
--   track, or below its own folder, at the track's level. Undo with
--   Ctrl+Z.
-- @version 2.0
-- @author NIRUX AUDIO

local OUTPUTS = {
  "Kick", "Kick Out", "Snare", "Snare Bottom", "Tom 1", "Tom 2", "Tom 3",
  "Tom 4", "Hi-hat", "Ride", "Cymbals", "Overheads", "Room", "Ambience",
  "Percussion", "Tom 5", "Tom 6", "Crushed", "Far",
}

local function find_fx(track)
  local n = reaper.TrackFX_GetCount(track)
  for fx = 0, n - 1 do
    local _, name = reaper.TrackFX_GetFXName(track, fx, "")
    if name and name:upper():find("NIRUDRUMS", 1, true) then
      return fx
    end
  end
  return nil
end

-- Turn off every "<channel> To Main" switch of the plugin.
local function stems_only(track, fx)
  local count = 0
  for p = 0, reaper.TrackFX_GetNumParams(track, fx) - 1 do
    local _, pname = reaper.TrackFX_GetParamName(track, fx, p, "")
    if pname and pname:sub(-8) == " To Main" then
      reaper.TrackFX_SetParam(track, fx, p, 0)
      count = count + 1
    end
  end
  return count
end

local function depth_of(i)
  return math.floor(reaper.GetMediaTrackInfo_Value(reaper.GetTrack(0, i), "I_FOLDERDEPTH"))
end

-- Does the track already send to an output track built by this script?
local function already_built(track)
  local names = {}
  for _, n in ipairs(OUTPUTS) do names[n] = true end
  local found = 0
  for s = 0, reaper.GetTrackNumSends(track, 0) - 1 do
    local dest = reaper.GetTrackSendInfo_Value(track, 0, s, "P_DESTTRACK")
    local _, name = reaper.GetSetMediaTrackInfo_String(dest, "P_NAME", "", false)
    if names[name] then found = found + 1 end
  end
  return found >= 8
end

local function main()
  local track = reaper.GetSelectedTrack(0, 0)
  if not track then
    reaper.ShowMessageBox("Select the track with NIRUDRUMS first.", "NIRUDRUMS", 0)
    return
  end
  local fx = find_fx(track)
  if not fx then
    reaper.ShowMessageBox("There is no NIRUDRUMS on the selected track.", "NIRUDRUMS", 0)
    return
  end
  if already_built(track) then
    reaper.ShowMessageBox("This track already feeds NIRUDRUMS output tracks. " ..
      "Remove them first to build them again.", "NIRUDRUMS", 0)
    return
  end
  local ok = reaper.ShowMessageBox(
    "Build " .. #OUTPUTS .. " output tracks in a folder below this track?\n\n" ..
    "NIRUDRUMS' channels will play only on their own outputs " ..
    "(To Main off), and the folder becomes the drum bus.",
    "NIRUDRUMS", 1)
  if ok ~= 1 then
    return
  end

  reaper.Undo_BeginBlock()
  reaper.PreventUIRefresh(1)

  reaper.SetMediaTrackInfo_Value(track, "I_NCHAN", 2 + 2 * #OUTPUTS)
  stems_only(track, fx)

  -- Where the new folder goes: right after the track, or after the last
  -- track of the track's own folder, at the track's level. `level` counts
  -- open folders before a track (REAPER's I_FOLDERDEPTH: 1 opens a
  -- folder, -n closes n).
  local idx = math.floor(reaper.GetMediaTrackInfo_Value(track, "IP_TRACKNUMBER")) - 1
  local count = reaper.CountTracks(0)
  local level = 0
  for i = 0, idx - 1 do
    level = level + depth_of(i)
  end
  local own = depth_of(idx)
  local last_in = idx
  local after = level + own
  while after > level and last_in < count - 1 do
    last_in = last_in + 1
    after = after + depth_of(last_in)
  end
  -- The track (or its folder's last track) now ends at the track's
  -- level; folders it closed beyond that close after our folder instead.
  local extra = math.min(0, after - level)
  local last_track = reaper.GetTrack(0, last_in)
  reaper.SetMediaTrackInfo_Value(last_track, "I_FOLDERDEPTH", depth_of(last_in) - (after - level))

  -- The instrument track feeds the folder through sends only. A track
  -- that is a folder keeps its master send: its own children go through
  -- it (its outputs 1/2 are silent with To Main off anyway).
  if own <= 0 then
    reaper.SetMediaTrackInfo_Value(track, "B_MAINSEND", 0)
  end

  local _, base = reaper.GetSetMediaTrackInfo_String(track, "P_NAME", "", false)
  if base == nil or base == "" then
    base = "NIRUDRUMS"
  end
  local at = last_in + 1
  reaper.InsertTrackAtIndex(at, true)
  local bus = reaper.GetTrack(0, at)
  reaper.GetSetMediaTrackInfo_String(bus, "P_NAME", base .. " Outputs", true)
  reaper.SetMediaTrackInfo_Value(bus, "I_FOLDERDEPTH", 1)

  local last = nil
  for i, name in ipairs(OUTPUTS) do
    local idx_c = at + i
    reaper.InsertTrackAtIndex(idx_c, true)
    local child = reaper.GetTrack(0, idx_c)
    reaper.GetSetMediaTrackInfo_String(child, "P_NAME", name, true)
    reaper.SetMediaTrackInfo_Value(child, "I_FOLDERDEPTH", 0)
    -- A send from the instrument track: its pair 3/4, 5/6, ... to 1/2.
    local send = reaper.CreateTrackSend(track, child)
    if send >= 0 then
      reaper.SetTrackSendInfo_Value(track, 0, send, "I_SRCCHAN", 2 * i)
      reaper.SetTrackSendInfo_Value(track, 0, send, "I_DSTCHAN", 0)
      reaper.SetTrackSendInfo_Value(track, 0, send, "I_SENDMODE", 0)
    end
    last = child
  end
  if last then
    -- -1 closes our folder; outer folders the track closed close here too.
    reaper.SetMediaTrackInfo_Value(last, "I_FOLDERDEPTH", -1 + extra)
  end

  reaper.PreventUIRefresh(-1)
  reaper.TrackList_AdjustWindows(false)
  reaper.UpdateArrange()
  reaper.Undo_EndBlock("NIRUDRUMS: build multichannel tracks", -1)
end

main()
