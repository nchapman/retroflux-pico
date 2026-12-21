
-- Observe both host steps without changing the 30 Hz guest's CPU budget.
-- One run reads the result on draw return, the other on next tick entry.
local __rf_init=_init
function _init()
 if __rf_init then __rf_init() end
 if _update60 or not _update or not _draw then stop('expected 30 hz') end
 local update,draw=_update,_draw
 __rf_stride=2
 local pending=false
 local function tick()
  -- Also covers a skipped draw, even on the final update.
  if pending then extcmd('screen',1) end
  if __rf_step>#__rf_pads/2 then
   printh('retroflux:complete:2')
   stop()
  end
  extcmd('screen',1)
  pending=true
  __rf_input()
  update()
  __rf_step+=2
 end
 local function render()
  draw()
  if not @DEFER@ then
   extcmd('screen',1)
   pending=false
  end
  if _update60 or _update!=tick or _draw!=render then stop('changed callbacks') end
 end
 _update=tick
 _draw=render
end
