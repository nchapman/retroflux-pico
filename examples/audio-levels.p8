pico-8 cartridge // http://www.pico-8.com
version 42
__lua__
n=0
function _update60()
 n+=1
 if n==10 and recording then extcmd("audio_rec") end
 if n==24 then
  -- Use fresh channels, with rests between groups to reset phase.
  local masks={1,3,5,6,7,7,7,7}
  for t=0,2 do
   local base=0x3200+t*68
   for i=0,31 do
    local group=flr(i/4)
    local active=band(masks[group+1],shl(1,t))!=0
    local vol=active and i%4!=3 and 7 or 0
    local key=33
    if group==5 and t==0 then key=21 end
    if group==6 and t==2 then key=21 end
    if group==7 and t==2 then key+=192 end
    poke(base+i*2,key,vol*2)
   end
   poke(base+64,0,8,0,0)
   sfx(t,t+1)
  end
 end
 if n==180 and recording then extcmd("audio_end",1) printh("retroflux:audio") end
end
function _draw() cls(1) end
