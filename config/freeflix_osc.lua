-- FreeFlix — confort de lecture mpv (petit complément à ModernZ)
--
-- 1) Avancer / reculer AU CLAVIER, et afficher la barre au passage.
--    ModernZ ne réaffiche pas toujours son OSC sur un saut relatif. On prend
--    donc la touche en charge : on FAIT le seek (sinon la touche ne fait plus
--    rien — c'était le bug « la flèche droite n'avance plus »), puis on
--    demande l'affichage de la barre.
--
-- 2) Sans ModernZ : seul le seek est fait, rien ne casse.

local mp = require 'mp'

local function show_osc()
    mp.commandv("script-message-to", "modernz", "osc-show")
end

-- Touche → déplacement (secondes, négatif = reculer).
local seeks = {
    ["LEFT"]        = -5,
    ["RIGHT"]       =  5,
    ["PGUP"]        = -60,
    ["PGDWN"]       =  60,
    ["Shift+LEFT"]  = -1,
    ["Shift+RIGHT"] =  1,
    ["Ctrl+LEFT"]   = -30,
    ["Ctrl+RIGHT"]  =  30,
}

for key, step in pairs(seeks) do
    mp.add_forced_key_binding(key, "ff-seek-" .. key, function()
        -- Le vrai saut, celui que mpv faisait avant notre interception.
        mp.commandv("seek", tostring(step), "relative")
        show_osc()
    end, { repeatable = true })
end

-- Un seek venu d'ailleurs (boutons de ModernZ, chapitres, souris) aussi.
mp.register_event("seek", show_osc)
mp.observe_property("seeking", "bool", function(_, v)
    if v then show_osc() end
end)

-- Message direct pour les autres parties de FreeFlix.
mp.register_script_message("show-osc", show_osc)
