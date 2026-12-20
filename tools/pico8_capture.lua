-- Diagnostic prelude. Preserve the cart's own explicit srand calls.
local __rf_pads="@PADS@"
local __rf_step=1
local __rf_stride=1
local __rf_held={}
local __rf_edges=0
local function __rf_input()
 local mask=tonum("0x"..sub(__rf_pads,__rf_step*2-1,__rf_step*2))
 poke(0x5f4c,mask)
 __rf_edges=0
 local delay,rate=peek(0x5f5c,2)
 if delay==0 then delay=15 end
 if rate==0 then rate=4 end
 local scale=2/__rf_stride
 for b=0,5 do
  local bit=1<<b
  if (mask&bit)==0 then
   __rf_held[b]=nil
  else
   local age=(__rf_held[b] or -1)+1
   __rf_held[b]=age
   local since=age-delay*scale
   if age==0 or (delay!=255 and since>=0 and since%(rate*scale)==0) then
    __rf_edges|=bit
   end
  end
 end
end
-- Writing the button register affects btn(), not native btnp() bookkeeping.
function btnp(b,p)
 if b==nil then return (p or 0)==0 and __rf_edges or 0 end
 return (p or 0)==0 and (__rf_edges&(1<<b))!=0
end
srand(1)
-- @CART@
local __rf_init=_init
local __rf_update
local function __rf_tick()
 if __rf_step>#__rf_pads/2 then
  extcmd('screen',1)
  extcmd('video',1)
  printh('retroflux:complete:'..__rf_stride)
  stop()
 end
 if __rf_step==1 then extcmd('rec_frames') end
 __rf_input()
 __rf_update()
 if (_update60 or _update)!=__rf_tick then
  stop('changed update callback')
 end
 __rf_step+=__rf_stride
end
function _init()
 if __rf_init then __rf_init() end
 __rf_update=_update60 or _update
 if not __rf_update or not _draw then stop('callbacks required') end
 if _update60 then
  _update60=__rf_tick
 else
  __rf_stride=2
  _update=__rf_tick
 end
end
