-- FreeFlix — the way the player of the application works, for mpv.
--
--   LEFT / RIGHT, J / L   10 s back or forward     UP / DOWN   volume
--   K, SPACE              pause                    A, C        sound, subtitles
--   I, ENTER              skip the opening, the recap or the credits
--   N                     next episode             Y           even loudness
--
-- Every key can be changed in input.conf: a line there wins over this file,
-- except for the seek keys, which also bring the bar of ModernZ back.
-- Works alone in any mpv; the episode features need the FreeFlix terminal.

local mp = require 'mp'
local utils = require 'mp.utils'

local function option(name)
    local all = mp.get_property_native("options/script-opts")
    local value = type(all) == "table" and all[name] or nil
    return value ~= "" and value or nil
end

local series = option("freeflix-series")
local has_next = option("freeflix-next") == "1"
local french = (option("freeflix-lang") or os.getenv("LANG") or "en"):sub(1, 2) == "fr"

local function say(fr, en) return french and fr or en end

-- ─── Seeking ────────────────────────────────────────────────

local function show_osc()
    mp.commandv("script-message-to", "modernz", "osc-show")
end

-- Key → seconds, negative to go back. A forced binding REPLACES what mpv
-- does with the key, so the seek is done here.
local seeks = {
    ["LEFT"]        = -10,
    ["RIGHT"]       =  10,
    ["j"]           = -10,
    ["l"]           =  10,
    ["PGUP"]        = -60,
    ["PGDWN"]       =  60,
    ["Shift+LEFT"]  = -1,
    ["Shift+RIGHT"] =  1,
    ["Ctrl+LEFT"]   = -30,
    ["Ctrl+RIGHT"]  =  30,
}

for key, step in pairs(seeks) do
    mp.add_forced_key_binding(key, "ff-seek-" .. key, function()
        mp.commandv("seek", tostring(step), "relative+exact")
        show_osc()
    end, { repeatable = true })
end

mp.register_event("seek", show_osc)
mp.observe_property("seeking", "bool", function(_, v)
    if v then show_osc() end
end)
mp.register_script_message("show-osc", show_osc)

-- ─── Choices kept from one video to the next ────────────────

local choices_path = mp.command_native({ "expand-path", "~~/freeflix-choices.json" })

local function read_choices()
    local file = io.open(choices_path, "r")
    if not file then return {} end
    local found = utils.parse_json(file:read("*a") or "")
    file:close()
    return type(found) == "table" and found or {}
end

-- Read again before writing: another window may have saved its own.
local function keep(change)
    local all = read_choices()
    change(all)
    local text = utils.format_json(all)
    if not text then return end
    local file = io.open(choices_path .. ".part", "w")
    if not file then return end
    file:write(text)
    file:close()
    -- Windows does not rename over an existing file.
    if not os.rename(choices_path .. ".part", choices_path) then
        os.remove(choices_path)
        os.rename(choices_path .. ".part", choices_path)
    end
end

local EVEN = "lavfi=[dynaudnorm=f=300:g=21:p=0.9:m=6]"
local even = false

local function set_even(on)
    even = on
    mp.commandv("af", on and "add" or "remove", "@ffeven:" .. EVEN)
end

local ready = false  -- what mpv chooses by itself is not a choice

local function language(kind)
    return mp.get_property("current-tracks/" .. kind .. "/lang")
end

local function pick(kind, property, wanted)
    if not wanted or language(kind) == wanted then return end
    for _, track in ipairs(mp.get_property_native("track-list") or {}) do
        if track.type == kind and track.lang == wanted then
            mp.set_property_number(property, track.id)
            return
        end
    end
end

mp.register_event("file-loaded", function()
    local all = read_choices()
    local own = series and type(all.series) == "table" and all.series[series] or {}
    pick("audio", "aid", own.audio)
    if own.subtitle == "no" then
        mp.set_property("sid", "no")
    else
        pick("sub", "sid", own.subtitle)
    end
    mp.add_timeout(1, function() ready = true end)
end)

mp.register_event("end-file", function() ready = false end)

local function remember(kind, value)
    if not ready or not series or not value then return end
    keep(function(all)
        if type(all.series) ~= "table" then all.series = {} end
        local own = all.series[series] or {}
        own[kind] = value
        own.at = os.time()
        all.series[series] = own
        -- The oldest leave when the list grows long.
        local count, oldest = 0, nil
        for name, entry in pairs(all.series) do
            count = count + 1
            if not oldest or (entry.at or 0) < (all.series[oldest].at or 0) then
                oldest = name
            end
        end
        if count > 300 then all.series[oldest] = nil end
    end)
end

mp.observe_property("aid", "native", function()
    remember("audio", language("audio"))
end)
mp.observe_property("sid", "native", function(_, id)
    remember("subtitle", id == false and "no" or language("sub"))
end)

local before = read_choices()
-- A volume given on the command line is an order.
if type(before.volume) == "number" and not mp.get_property_bool("option-info/volume/set-from-commandline") then
    mp.set_property_number("volume", math.max(5, math.min(before.volume, 200)))
end
if before.even then set_even(true) end

local volume_timer
mp.observe_property("volume", "number", function(_, value)
    if not ready or not value then return end
    if volume_timer then volume_timer:kill() end
    volume_timer = mp.add_timeout(1, function()
        keep(function(all) all.volume = value end)
    end)
end)

-- ─── Opening, credits, next episode ─────────────────────────

local segments, current, countdown = {}, nil, nil
local overlay = mp.create_osd_overlay("ass-events")

local function prompt(text)
    if not text then return overlay:remove() end
    overlay.res_x, overlay.res_y = 1280, 720
    overlay.data = "{\\an3\\pos(1240,600)\\fs28\\bord2\\shad0\\b1"
        .. "\\1c&H4AB4E8&\\3c&H100C0C&}" .. text
    overlay:update()
end

local function next_episode()
    if has_next then
        prompt(nil)
        mp.osd_message(say("Épisode suivant…", "Next episode…"), 3)
        -- FreeFlix listens; leave it the time to hear before closing.
        mp.commandv("script-message", "freeflix-next")
        mp.add_timeout(0.4, function() mp.command("quit") end)
    elseif (mp.get_property_number("playlist-count") or 1) > 1 then
        mp.command("playlist-next")
    else
        mp.osd_message(say("Pas d'épisode suivant", "No next episode"), 2)
    end
end

local function stop_countdown()
    if not countdown then return end
    countdown:kill()
    countdown = nil
    mp.remove_key_binding("ff-stay")
    mp.remove_key_binding("ff-enter")
    prompt(nil)
end

local function skip()
    local segment = current
    if countdown or (segment and segment.kind == "outro" and has_next) then
        stop_countdown()
        next_episode()
    elseif segment then
        mp.commandv("seek", tostring(segment["end"]), "absolute+exact")
    end
end

mp.observe_property("time-pos", "number", function(_, position)
    if not position or countdown then return end
    local found
    for _, segment in ipairs(segments) do
        if position >= segment.start and position < segment["end"] - 1 then
            found = segment
            break
        end
    end
    if found == current then return end
    current = found
    if not found then
        mp.remove_key_binding("ff-enter")
        return prompt(nil)
    end
    mp.add_forced_key_binding("ENTER", "ff-enter", skip)
    local label = say("Passer le générique", "Skip the credits")
    if found.kind == "intro" then
        label = say("Passer l'intro", "Skip the intro")
    elseif found.kind == "recap" then
        label = say("Passer le résumé", "Skip the recap")
    elseif has_next then
        label = say("Épisode suivant", "Next episode")
    end
    prompt(label .. "  [I]")
end)

mp.register_script_message("freeflix-segments", function(text)
    local found = utils.parse_json(text or "")
    if type(found) == "table" then segments = found end
end)

-- The video stays on its last picture (keep-open): go on by itself.
mp.observe_property("eof-reached", "bool", function(_, ended)
    if not ended then return stop_countdown() end
    if not has_next or countdown then return end
    local left = 8
    local function show()
        prompt(say("Épisode suivant dans ", "Next episode in ") .. left
            .. say(" s  [Entrée]   Rester  [Échap]", " s  [Enter]   Stay  [Esc]"))
    end
    countdown = mp.add_periodic_timer(1, function()
        left = left - 1
        if left > 0 then return show() end
        stop_countdown()
        next_episode()
    end)
    mp.add_forced_key_binding("ESC", "ff-stay", stop_countdown)
    mp.add_forced_key_binding("ENTER", "ff-enter", skip)
    show()
end)

-- ─── Keys ───────────────────────────────────────────────────

local function key(name, id, action, repeatable)
    mp.add_key_binding(name, "ff-" .. id, action, { repeatable = repeatable })
end

key("k", "pause", function() mp.command("cycle pause") show_osc() end)
key("UP", "louder", function() mp.command("add volume 5") end, true)
key("DOWN", "quieter", function() mp.command("add volume -5") end, true)
key("a", "audio", function() mp.command("cycle audio") end)
key("c", "subtitle", function() mp.command("cycle sub") end)
key("n", "next", next_episode)
key("i", "skip", function()
    -- Nothing to skip: the usual page of figures.
    if current then skip() else mp.command("script-binding stats/display-stats") end
end)
key("y", "even", function()
    set_even(not even)
    keep(function(all) all.even = even end)
    mp.osd_message(even and say("Volume égalisé", "Even loudness")
        or say("Volume d'origine", "Original loudness"), 2)
end)

-- ─── Videos opened outside FreeFlix ─────────────────────────

-- Same start as the application for a stream: read its beginning, not five
-- pieces of it, and accept the pieces hidden behind another extension.
mp.add_hook("on_load", 20, function()
    local path = mp.get_property("stream-open-filename") or ""
    if option("freeflix-key") or not path:find("^https?://") then return end
    mp.set_property("file-local-options/demuxer-lavf-analyzeduration", "0.1")
    mp.set_property("file-local-options/demuxer-lavf-probesize", "200000")
    if (mp.get_property("demuxer-lavf-o") or "") == "" then
        mp.set_property("file-local-options/demuxer-lavf-o",
            "extension_picky=0,allowed_extensions=ALL")
    end
end)
