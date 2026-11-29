-- @description NIRUDRUMS: humanize selected MIDI items
-- @about
--   Bakes NIRUDRUMS' drummer into the notes of the selected MIDI items
--   (only the selected notes when some are selected), so the feel can be
--   seen and edited in the MIDI editor. Set NIRUDRUMS' own Humanize to 0
--   afterwards, or the plugin humanizes the notes a second time.
--
--   The same model as the plugin: a feel per piece from the drummer
--   style (snare behind, hats pushing, kick on the grid), the Feel
--   setting, a slow correlated drift of the time feel over the song,
--   louder hits a little later, small jitter, accents by position in the
--   bar, fatigue in fast runs, the weaker hand in fast repeats, and
--   spread for hits on several pieces at the same moment. Notes keep
--   their length. Undo with Ctrl+Z.
-- @version 1.1
-- @author NIRUX AUDIO

-- Pieces: 1 kick, 2 snare, 3 toms, 4 hi-hat, 5 ride, 6 cymbals, 7 perc.
local PIECE_OF = {}
for _, k in ipairs({35, 36}) do PIECE_OF[k] = 1 end
for _, k in ipairs({25, 37, 38, 39, 40}) do PIECE_OF[k] = 2 end
for _, k in ipairs({32, 33, 41, 43, 45, 47, 48, 50}) do PIECE_OF[k] = 3 end
for _, k in ipairs({21, 22, 23, 24, 42, 44, 46}) do PIECE_OF[k] = 4 end
for _, k in ipairs({30, 34, 51, 53, 59}) do PIECE_OF[k] = 5 end
for _, k in ipairs({26, 27, 28, 29, 31, 49, 52, 55, 57}) do PIECE_OF[k] = 6 end

-- feel (ms per piece), jitter, drift, vel jitter, accent, backbeat,
-- fatigue, flam, vel timing, weak hand level and lag.
local PROFILES = {
  { name = "Tight Studio",   feel = {0, 1, 0.5, -1, -0.5, 1, 0},  jitter = 1.2, drift = 1.5, vel = 0.05, accent = 0.06, back = 0.03, fatigue = 0.3, flam = 2, vt = 1.0, hand = 0.04, lag = 0.6 },
  { name = "Live Doom",      feel = {2, 6, 5, 2, 3, 7, 3},        jitter = 3.0, drift = 4.5, vel = 0.08, accent = 0.14, back = 0.06, fatigue = 0.4, flam = 5, vt = 3.0, hand = 0.07, lag = 1.5 },
  { name = "Laid-back Goth", feel = {0.5, 8, 3, 1, 2, 3, 2},      jitter = 1.8, drift = 2.5, vel = 0.05, accent = 0.08, back = 0.05, fatigue = 0.3, flam = 3, vt = 1.5, hand = 0.05, lag = 0.8 },
  { name = "Driving Rock",   feel = {-1.5, 2, 0, -4, -3, 0.5, -1}, jitter = 2.0, drift = 3.0, vel = 0.07, accent = 0.12, back = 0.10, fatigue = 0.5, flam = 3, vt = 1.5, hand = 0.06, lag = 1.0 },
  { name = "Sloppy Punk",    feel = {-3, -2, -2, -5, -4, -1, -3}, jitter = 5.5, drift = 6.0, vel = 0.14, accent = 0.10, back = 0.04, fatigue = 1.0, flam = 7, vt = 2.5, hand = 0.12, lag = 2.5 },
  { name = "Ritual",         feel = {1, 3, 2, 2, 2, 4, 1},        jitter = 3.5, drift = 5.0, vel = 0.11, accent = 0.20, back = 0.00, fatigue = 0.6, flam = 6, vt = 2.5, hand = 0.08, lag = 1.5 },
}

-- A repeatable random value -1..1 for (seed, n).
local function hash(seed, n)
  local x = math.sin(seed * 12.9898 + n * 78.233) * 43758.5453
  return (x - math.floor(x)) * 2 - 1
end

local function normal(seed, n)
  return (hash(seed, n) + hash(seed + 1.7, n) + hash(seed + 3.1, n)) * 0.577
end

-- Smooth value noise over x (knots at integers), -1..1.
local function value_noise(x, seed)
  local i = math.floor(x)
  local t = x - i
  local a, b = hash(seed, i), hash(seed, i + 1)
  local s = t * t * (3 - 2 * t)
  return a + (b - a) * s
end

local function drift_at(qn, seed)
  return 1.05 * value_noise(qn / 16, seed + 0.31) + 0.65 * value_noise(qn / 4, seed + 0.77)
end

local function accent_of(qn)
  local in_bar = qn % 4
  local frac = in_bar - math.floor(in_bar)
  local a
  if in_bar < 0.03 or in_bar > 3.97 then
    a = 1.0
  elseif frac < 0.03 or frac > 0.97 then
    a = 0.45
  elseif math.abs(frac - 0.5) < 0.03 then
    a = -0.1
  else
    a = -0.6
  end
  local backbeat = math.abs(in_bar - 1) < 0.03 or math.abs(in_bar - 3) < 0.03
  return a, backbeat
end

local function clamp(v, lo, hi)
  if v < lo then return lo end
  if v > hi then return hi end
  return v
end

local function ask()
  local ok, csv = reaper.GetUserInputs("NIRUDRUMS: humanize", 5,
    "Humanize (0-100),Drummer (1-6),Feel (-1 ahead 0 on 1 behind),Max shift ms (5-25),Take (1-16),extrawidth=80",
    "50,1,0,20,1")
  if not ok then
    return nil
  end
  local v = {}
  for f in (csv .. ","):gmatch("([^,]*),") do
    v[#v + 1] = tonumber(f)
  end
  return {
    amount = clamp((v[1] or 50) / 100, 0, 1),
    profile = PROFILES[clamp(math.floor(v[2] or 1), 1, #PROFILES)],
    feel = clamp(v[3] or 0, -1, 1),
    max_ms = clamp(v[4] or 20, 5, 25),
    take = clamp(math.floor(v[5] or 1), 1, 16),
  }
end

local function humanize_take(take, s)
  local _, notes = reaper.MIDI_CountEvts(take)
  if notes == 0 then
    return 0
  end
  local any_selected = false
  local list = {}
  for i = 0, notes - 1 do
    local _, sel, muted, sppq, eppq, chan, pitch, vel = reaper.MIDI_GetNote(take, i)
    list[#list + 1] = { i = i, sel = sel, muted = muted, s = sppq, e = eppq, chan = chan, pitch = pitch, vel = vel }
    if sel then
      any_selected = true
    end
  end
  local prof = s.profile
  local seed = s.take * 7.13
  -- Notes may not move before the item's start: REAPER would cut them
  -- there and shorten them.
  local item = reaper.GetMediaItemTake_Item(take)
  local first_ppq = reaper.MIDI_GetPPQPosFromProjTime(take,
    reaper.GetMediaItemInfo_Value(item, "D_POSITION"))
  local last_time = {}
  local fatigue = {}
  local hand = {}
  local changed = 0
  for n, note in ipairs(list) do
    if note.sel or not any_selected then
      local piece = PIECE_OF[note.pitch] or 7
      local t = reaper.MIDI_GetProjTimeFromPPQPos(take, note.s)
      local qn = reaper.TimeMap2_timeToQN(0, t)
      local v = note.vel / 127
      -- Fatigue and hands from the gaps between hits on this piece.
      local ioi = t - (last_time[piece] or -1e9)
      last_time[piece] = t
      local f = fatigue[piece] or 0
      if ioi < 0.16 then
        f = math.min(1, f + prof.fatigue * 0.1 * (0.16 - ioi) / 0.16)
      else
        f = f * math.exp(-(ioi - 0.16) / 0.6)
      end
      fatigue[piece] = f
      local h = 0
      if ioi < 0.25 and piece ~= 1 then
        h = 1 - (hand[piece] or 0)
      end
      hand[piece] = h
      local id = math.floor(qn * 960 + 0.5) + piece * 1000003
      -- Timing.
      local ms = prof.feel[piece] + s.feel * 6
      ms = ms + prof.drift * drift_at(qn, seed)
      ms = ms + prof.vt * (v - 0.6)
      ms = ms + prof.jitter * (1 + 1.5 * f) * normal(seed, id)
      ms = ms + 3 * f * prof.fatigue
      if h == 1 then
        ms = ms + prof.lag
      end
      -- Several pieces at the same moment: spread like hands and feet.
      local prev = list[n - 1]
      if prev and math.abs(prev.s - note.s) < 2 and (PIECE_OF[prev.pitch] or 7) ~= piece then
        ms = ms + prof.flam * (0.35 + 0.65 * math.abs(hash(seed + 9, id)))
      end
      ms = clamp(ms * s.amount, -s.max_ms, s.max_ms)
      -- Velocity.
      local a, back = accent_of(qn)
      local acc = prof.accent * a
      if back and piece == 2 then
        acc = acc + prof.back
      end
      v = v * (1 + s.amount * acc)
      v = v * (1 + s.amount * prof.vel * normal(seed + 5, id))
      v = v * (1 - s.amount * 0.22 * f)
      if h == 1 then
        v = v * (1 - s.amount * prof.hand)
      end
      local vel = clamp(math.floor(v * 127 + 0.5), 1, 127)
      local start = reaper.MIDI_GetPPQPosFromProjTime(take, t + ms / 1000)
      start = math.max(start, math.min(note.s, first_ppq))
      local shift = start - note.s
      reaper.MIDI_SetNote(take, note.i, note.sel, note.muted, note.s + shift, note.e + shift,
        note.chan, note.pitch, vel, true)
      changed = changed + 1
    end
  end
  reaper.MIDI_Sort(take)
  return changed
end

local function main()
  local items = reaper.CountSelectedMediaItems(0)
  if items == 0 then
    reaper.ShowMessageBox("Select one or more MIDI items first.", "NIRUDRUMS", 0)
    return
  end
  local s = ask()
  if not s then
    return
  end
  reaper.Undo_BeginBlock()
  local total = 0
  for i = 0, items - 1 do
    local item = reaper.GetSelectedMediaItem(0, i)
    local take = reaper.GetActiveTake(item)
    if take and reaper.TakeIsMIDI(take) then
      total = total + humanize_take(take, s)
    end
  end
  reaper.UpdateArrange()
  reaper.Undo_EndBlock("NIRUDRUMS: humanize " .. total .. " notes (" .. s.profile.name .. ")", -1)
end

main()
