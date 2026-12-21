pico-8 cartridge // http://www.pico-8.com
version 42
__lua__
n=0
function _update60()
 n+=1
 if n==10 and recording then extcmd("audio_rec") end
 if n==24 then
  for t=0,1 do
   local base=0x3200+t*68
   for i=0,31 do
    local group=flr(i/4)
    local note=i%4
    local key=33-12*t
    local fx=0
    if mode==1 then
     fx=group
     key+=note*3
    end
    local vol=note==3 and 0 or 4
    poke(base+i*2,key+64*(t==0 and 3 or 0),vol*2+fx*16)
   end
   poke(base+64,0,mode==2 and 4 or 8,0,0)
  end
  if mode==2 then
   poke(0x3100,64,0,66,67,64,1,194,67)
   music(0)
  else
   sfx(0,1)
   if mode==3 then sfx(1,2) end
  end
 end
 if n==180 and recording then extcmd("audio_end",1) printh("retroflux:audio") end
end
function _draw() cls(1) end
