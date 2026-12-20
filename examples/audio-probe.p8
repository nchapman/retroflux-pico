pico-8 cartridge // http://www.pico-8.com
version 42
__lua__
n=0
function _update60()
 n+=1
 if n==10 and recording then extcmd("audio_rec") end
 if n==24 then
  for i=0,31 do
   local w=flr(i/4)
   poke(0x3200+i*2,33+64*(w%4),flr(w/4)+(i%4==3 and 0 or 14))
  end
  poke(0x3240,0,8,0,0)
  sfx(0,1)
 end
 if n==180 and recording then extcmd("audio_end",1) printh("retroflux:audio") end
end
function _draw() cls(1) end
