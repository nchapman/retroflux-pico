
-- Observe a stable 30 Hz cart on every host step. In the native run capture
-- the screen entering update and leaving draw. Independently check those
-- boundaries with a 60 Hz callback that only advances the cart on even steps.
local __rf_init=_init
function _init()
 if __rf_init then __rf_init() end
 if _update60 or not _update or not _draw then stop('expected 30 hz') end
 local update,draw=_update,_draw
 __rf_stride=2
 local due=true
 local pending=false
 local function tick()
  -- A missed draw still has an observable screen at the next tick.
  -- Read it before even the completion check, without forcing a draw.
  if pending then extcmd('screen',1) end
  pending=true
  if __rf_step>#__rf_pads/2 then
   printh('retroflux:complete:2')
   stop()
  end
  if @HALF@ then
   due=not due
   if not due then return end
  else
   extcmd('screen',1)
  end
  __rf_input()
  update()
  __rf_step+=2
 end
 local function render()
  if due then draw() end
  extcmd('screen',1)
  pending=false
  if (_update60 or _update)!=tick or _draw!=render then stop('changed callbacks') end
 end
 if @HALF@ then _update60=tick else _update=tick end
 _draw=render
end
