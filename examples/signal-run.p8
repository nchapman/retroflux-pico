pico-8 cartridge // http://www.pico-8.com
version 42
__lua__
-- signal run // catch the pulses
-- up/down: take control   x: auto
-- o: change the pulse instrument

function _init()
 tick=0
 lane=1
 auto=true
 score=0
 chain=0
 wave=3
 route={1,0,2,1,2,0}
 -- build an 8x8 ship in sprite ram
 local hull={0,2,14,127,31,6,2,0}
 for y=0,7 do
  for x=0,7 do
   sset(x,y,band(hull[y+1],1<<x)>0 and 7 or 0)
  end
 end
 sset(2,3,12)
 mset(0,0,1)
 fset(1,0,true)
end

function ping(key)
 -- one note, then silence
 poke(0x3200,key+64*(wave%4),12+flr(wave/4))
 poke(0x3241,6,0,0)
 sfx(0,0)
end

function _update60()
 local beat=flr(tick/40)%#route
 phase=tick%40
 target=route[beat+1]
 if btnp(2) then auto=false lane=max(0,lane-1) end
 if btnp(3) then auto=false lane=min(2,lane+1) end
 if btnp(4) then wave=(wave+1)%8 end
 if btnp(5) then auto=true end
 if auto and phase==8 then lane=target end
 if phase==32 then
  if lane==target then
   chain+=1
   score=(score+chain)%1000
   ping(28+target*5)
  else
   chain=0
   ping(12)
  end
 end
 tick=(tick+1)%240
end

function runway()
 print('signal run',3,3,7)
 print(auto and 'auto' or 'play',56,3,11)
 print('pts '..score,94,3,10)
 clip(0,12,128,53)
 for i=0,2 do
  local y=20+i*18
  rectfill(0,y-7,127,y+7,i==lane and 5 or 1)
  for x=0,144,16 do
   line(x-tick%16,y,x+3-tick%16,y,13)
  end
 end
 local x=114-phase*3
 local y=20+target*18
 if phase<32 or chain==0 then
  circ(x,y,5,9)
  circfill(x,y,2,10)
 else
  circ(18,y,phase-30,11)
 end
 local sy=20+lane*18
 pal(7,chain>0 and 11 or 7)
 spr(0,14,sy-3)
 pal()
 pset(12-tick%3,sy,9)
 clip()
 print('up/down fly  o tone  x auto',10,69,6)
end

function instruments()
 -- four independent visual probes
 for x=0,96,32 do rectfill(x,80,x+30,118,1) end
 print('lines',5,82,12)
 print('tiles',37,82,11)
 print('math',71,82,10)
 print('rng',106,82,14)
 camera(-15,-103)
 clip(0,90,31,28)
 for i=0,7 do
  local a=tick/120+i/8
  line(0,0,cos(a)*18,sin(a)*18,8+i)
 end
 clip()
 camera()
 -- copy the ship to tile 1, one packed row at a time
 for i=0,7 do memcpy(64*i+4,64*i,4) end
 map(0,0,35,92,1,1,1)
 spr(1,50,92,1,1,true,false)
 sspr(8,0,8,8,40,101,16,16,false,true)
 for i=0,27 do
  local a=(tick+i*4)/120
  pset(66+i,103+flr(10*sin(a)),10)
  pset(66+i,103+flr(10*cos(a)),12)
 end
 -- each pair should line up if rnd(0) leaves the stream alone
 for i=0,5 do
  srand(1+i+flr(tick/30))
  local a=flr(rnd(20))
  srand(1+i+flr(tick/30))
  rnd(0)
  local b=flr(rnd(20))
  pset(101+a,92+i*4,7)
  pset(101+b,93+i*4,14)
 end
end

function _draw()
 cls(2)
 runway()
 instruments()
 for i=0,15 do rectfill(i*8,120,i*8+7,127,i) end
end
