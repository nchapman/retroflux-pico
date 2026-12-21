pico-8 cartridge // http://www.pico-8.com
version 42
__lua__
-- signal run // console diagnostics
-- left/right: page   o: hold   x: fly
-- in flight: up/down steer, o tone, x auto
-- left from flight returns to the tests

function _init()
 names=split('display,base,hidden,palette,shapes,lines,patterns,sprites,map,font,math,rng,memory,lua,input,sfx,music,timing,curves,lettering,bits,tables,system,sweeps,arcade')
 page=1
 age=-1
 cartdata('retroflux_signal_run_v1')
 printh('signal run / diagnostics')
 menuitem(1,'restart tests',function() enter(1) hold=false end)
 hold=false
 boot={peek(0x5f22),peek(0x5f25),peek(0x5f54),peek(0x5f55)}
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
 for i=0,7 do memcpy(64*i+4,64*i,4) end
 for i=0,15 do mset(i,0,1) end
end

function ping(key)
 -- one note, then silence
 poke(0x3200,key+64*(wave%4),12+flr(wave/4))
 poke(0x3241,6,0,0)
 sfx(0,0)
end

function fly()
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

function game()
 cls(2)
 runway()
 instruments()
 for i=0,15 do rectfill(i*8,120,i*8+7,127,i) end
end

-- readouts: same value as text and raw 16.16 bits.
-- four 32-bit words per scanline, low bit first.
function readout(label,v)
 local y=18+row*12
 print(label,5,y,6)
 print(tostr(v,true),77,y,10)
 for i=0,31 do
  pset(row%4*32+i,114+flr(row/4),band(v,0x0.0001<<i)==0 and 5 or 10)
 end
 row+=1
end

function display()
 rect(0,0,127,127,11)
 rect(2,13,125,111,12)
 for y=0,7 do
  for x=0,7 do
   local c=(x+y)%2==0 and 6 or 0
   rectfill(8+x*7,22+y*7,14+x*7,28+y*7,c)
  end
 end
 for i=0,47 do
  line(72+i,22,72+i,47,7*(i%2))
  line(72,52+i,119,52+i,7*(i%2))
 end
 print('128 x 128',12,87,7)
 print('1px edges',12,96,11)
end

function swatches()
 local bank=page==3 and 128 or 0
 for i=0,15 do
  pal(i,bank+i,1)
  local x=3+31*(i%4)
  local y=14+25*flr(i/4)
  rectfill(x,y,x+28,y+14,i)
  print(i+bank,x+9,y+17,7)
 end
end

function mapping()
 print('raw     draw    screen',6,17,6)
 for i=0,7 do
  local y=27+i*8
  rectfill(6,y,29,y+5,i)
  pal(i,15-i)
  rectfill(39,y,62,y+5,i)
  pal(i,i)
  rectfill(72,y,95,y+5,i+8)
  pal(i+8,128+i,1)
 end
 print('palt 0 / 7',6,98,7)
 spr(1,67,96)
 palt(0,false)
 palt(7,true)
 spr(1,85,96)
 palt()
end

function shapes()
 for i=0,5 do
  local x=12+20*i
  circ(x,30,i+3,8+i)
  circfill(x,52,i+3,8+i)
  rect(x-7,68,x+7,83,8+i)
  rectfill(x+6,104,x-6,90,8+i)
 end
end

function spokes()
 for j=0,3 do
  local x=33+62*(j%2)
  local y=38+49*flr(j/2)
  clip(x-28,y-22,56,44)
  camera(-x,-y)
  for i=0,15 do
   local a=i/16+age/240
   local r=18+j*4
   line(-0.75,0.5,r*cos(a),r*sin(a),i)
  end
  camera()
  clip()
 end
end

function patterns()
 local masks={0,0xaaaa,0x5555,0x5a5a,0xf0f0,0x8421,0x1248,0xffff}
 for i=0,7 do
  local y=17+i*12
  print(sub(tostr(masks[i+1],true),3,6),5,y+1,6)
  fillp(masks[i+1])
  rectfill(30,y,72,y+8,0xca)
  fillp(masks[i+1]+0.5)
  rectfill(78,y,120,y+8,0xca)
  fillp()
 end
end

function sprites()
 for i=0,3 do
  local x=8+30*i
  local h=i%2==1
  local v=i>=2
  spr(1,x,22,1,1,h,v)
  sspr(8,0,8,8,x,40,21,27,h,v)
  sspr(8,0,8,8,x+0.75,78,13,17,h,v)
 end
 print('normal  h      v      hv',5,103,6)
end

function tiles()
 print('layer 1 / scroll',5,18,6)
 map(0,0,-age%8,31,16,1,1)
 print('layer 2 / masked',5,51,6)
 map(0,0,0,64,16,1,2)
 print('tile '..mget(0,0)..' flags '..fget(1),5,83,10)
 print('sprite pixel '..sget(10,3),5,97,12)
end

function glyphs()
 for i=32,127 do
  print(chr(i),6+i%16*7,18+flr((i-32)/16)*10,7)
 end
 for i=128,159 do
  print(chr(i),6+i%8*14,78+flr((i-128)/8)*8,10)
 end
end

function numbers()
 readout('one third',1/3)
 readout('negative floor',flr(-0.25))
 readout('overflow',32767+2)
 readout('divide by zero',1/0)
 readout('sqrt 2',sqrt(2))
 readout('sin 1/8',sin(0.125))
 readout('atan2 1,2',atan2(1,2))
 readout('rotate',rotl(1,7))
end

function randoms()
 srand(1)
 readout('seed 1 / first',rnd(8))
 readout('second',rnd(8))
 srand(1)
 readout('zero range',rnd(0))
 readout('after zero',rnd(8))
 srand(42)
 readout('seed 42',rnd())
 readout('negative',rnd(-5))
 readout('fraction',rnd(0.125))
 readout('pick',rnd({2,4,8,16}))
end

function memory()
 readout('boot clip x',boot[1])
 readout('boot pen',boot[2])
 readout('sprite page',boot[3])
 readout('screen page',boot[4])
 memset(0x4300,0x5a,8)
 poke2(0x4300,0x1234)
 readout('low byte',peek(0x4300))
 readout('word',peek2(0x4300))
 memcpy(0x4301,0x4300,5)
 readout('overlap',peek4(0x4300))
 mset(0,32,0x43)
 readout('shared gfx',sget(1,64))
end

function language()
 local a={3,5,7}
 add(a,9)
 del(a,5)
 local n=0
 for v in all(a) do n=n*10+v end
 readout('all / del',n)
 local function bump() n+=1 return n end
 readout('capture',bump())
 readout('substring',ord(sub('abc',2)))
 readout('split',split('7,8,9')[2])
 local co=cocreate(function() yield(13) return 21 end)
 local ok,v=coresume(co)
 readout('yield',v)
 ok,v=coresume(co)
 readout('return',v)
 assert(type(co)=='thread' and costatus(co)=='dead')
end

function controls()
 print(hold and 'test keys / o+x to exit' or 'o to test all six keys',5,20,6)
 print('l   r   u   d   o   x',14,39,7)
 for i=0,5 do
  local x=15+i*16
  circfill(x,56,6,btn(i) and 11 or 5)
  circfill(x,75,6,btnp(i) and 10 or 5)
 end
 print('green held / gold edge',13,94,6)
end

function sound()
 local active=flr(age/15)
 local waves=split('triangle,tilted,saw,square,pulse,organ,noise,phaser')
 for i=0,7 do
  local y=15+i*12
  rectfill(4,y,123,y+9,i==active and 5 or 1)
  print(i..' '..waves[i+1],9,y+2,7)
  if i==active then circfill(114,y+4,3,10) end
 end
end

function song()
 print('2 channels / loop / fade',6,21,6)
 for i=0,15 do
  local x=8+i*7
  rectfill(x,72-i%4*6,x+4,73,12)
  rectfill(x,79,x+4,83+i%3*5,14)
 end
 line(8+age%32*3.5,37,8+age%32*3.5,98,7)
 print('pattern '..stat(54),6,103,10)
end

-- note and speed helpers for the sound lab (slots 3-11)
function note(slot,i,key,w,v,fx)
 poke(0x3200+slot*68+i*2,key+64*(w%4),
  flr(w/4)%2+v*2+fx*16+(w>=8 and 128 or 0))
end

function speed(slot,n)
 poke(0x3241+slot*68,n,0,0)
end

function play_sweeps()
 if age==0 then
  for slot=3,6 do speed(slot,7) end
  for i=0,7 do
   local slide=i==0 and 0 or 1
   note(3,i,12+i*5,0,5,slide)
   note(4,i,47-i*5,2,4,slide)
   note(5,i,26+i%2*12,7,4,slide)
   note(6,i,43-i*3,4,5,3)
  end
 end
 if age%30==0 then sfx(3+flr(age/30),0) end
end

function sweeps()
 local labels=split('rise,fall,siren,zap')
 for i=0,3 do
  local y=16+i*25
  local active=flr(age/30)==i
  local ink=active and 10 or 13
  if active then rectfill(3,y,124,y+22,5) end
  print(labels[i+1],7,y+9,active and 7 or 6)
  -- trace the programmed keys, not a sample of mixer output
  local last_y
  for j=0,7 do
   local k=band(peek(0x3200+(3+i)*68+j*2),63)
   local x=34+j*12
   local h=y+20-flr(k/2.5)
   if j==0 or i==3 then pset(x,h,ink)
   else line(x-12,last_y,x,h,ink) end
   if i==3 then line(x,h,x+6,y+21,ink) end
   last_y=h
  end
  if active then
   local x=34+age%30*3
   line(x,y+1,x,y+21,8)
  end
 end
end

function play_arcade()
 if age==0 then
  -- a pulsing organ bed, fading independently of channel 1
  speed(8,8)
  local bass={12,19,24,27,22,19,15,19}
  for i=0,31 do
   note(8,i,bass[1+i%8],5,4,i%2==0 and 4 or 5)
  end
  poke(0x3104,8,65,194,67)
  music(1,700,1)
  -- soft noise burst, two-note bounce and a custom vibrating bell
  speed(9,5)
  speed(10,4)
  for i=0,3 do
   note(9,i,30-i*6,6,6-i,5)
   note(10,i,36+i%2*12,7,6-i,3)
  end
  speed(7,2)
  speed(11,10)
  for i=0,4 do note(7,i,24+i%2*7,0,7-i,5) end
  note(11,0,32,15,6,2)
  note(11,1,39,15,5,2)
 elseif age==18 then sfx(9,1)
 elseif age==42 then sfx(10,1)
 elseif age==66 or age==78 then sfx(11,1)
 elseif age==96 then music(-1,300) end
end

function arcade()
 print('organ + fx / 2 channels',7,18,7)
 local labels=split('fade in,hiss,bounce,bell x2,fade out')
 local beats={0,18,42,66,96,120}
 for i=1,5 do
  local y=23+i*15
  local active=age>=beats[i] and age<beats[i+1]
  print(labels[i],7,y,active and 10 or 6)
  rectfill(46,y,117,y+4,5)
  local x=46+flr(beats[i]*0.6)
  rectfill(x,y,45+flr(beats[i+1]*0.6),y+4,active and 10 or 12)
  if i==4 then line(92,y,92,y+4,5) end
 end
 local x=46+flr(age*0.6)
 line(x,35,x,105,7)
end

function curves()
 for i=0,3 do
  local x=5+i*30
  local r=min(10,max(2,i*4))
  rrect(x,16,26,20,r,8+i)
  rrectfill(x,40,26,20,r,8+i)
  oval(x,66,x+24,83,12+i)
  ovalfill(x,89,x+24,109,12+i)
 end
end

function lettering()
 cursor(6,17)
 color(10)
 print('cursor / color')
 print('\^o8ffoutline',7,31,7)
 print('\^uunderline',7,43,12)
 print('\^;183c7eff7e3c1800 custom',7,56,11)
 print('\^,12345678 bytes',7,68,9)
 mapdraw(0,0,0,83,16,1)
 for i=0,7 do tline(0,99+i,127,99+i,0,i/8) end
end

function bits()
 readout('not',bnot(5))
 readout('or',bor(5,2))
 readout('xor',bxor(5,3))
 readout('left shift',shl(9,4))
 readout('right shift',shr(-8,2))
 readout('logical',lshr(-8,2))
 readout('rotate right',rotr(3,4))
 readout('sign / clamp',sgn(0)*mid(-1,ceil(abs(-2.5)),8))
end

function tables()
 local a=pack(4,6,8)
 local m={__index={x=9}}
 setmetatable(a,m)
 rawset(a,1,5)
 readout('meta',rawequal(m,getmetatable(a)) and a.x or 0)
 readout('raw',rawlen(a)*10+rawget(a,1))
 readout('args',select(2,unpack(a)))
 local k,v=inext(a,1)
 readout('inext',k*10+v)
 readout('next',next({[7]=2}))
 readout('remove',deli(a,2))
 local n=0
 foreach(a,function(x) n+=x end)
 for i,x in ipairs(a) do n+=i*x end
 readout('iterate',n)
 for i,x in pairs({3,4}) do n+=x end
 readout('pairs',n+count(a))
end

function system()
 poke4(0x4300,0x1234.abcd)
 readout('poke4',peek4(0x4300))
 reload(0x4300,0,4)
 readout('reload',peek4(0x4300))
 local old=dget(63)
 dset(63,5.25)
 local saved=dget(63)
 dset(63,old)
 readout('save slot',saved)
 readout('string',tonum(tostring(42)))
 readout('time alias',time()-t())
 pset(120,112,9)
 readout('pixel',pget(120,112))
 readout('sfx channel',channel)
 readout('camera reset',peek4(0x5f28))
end

function timing()
 readout('clock',t())
 readout('updates',age+1)
 readout('60 hz phase',age%60)
 readout('30 hz phase',flr(age/2)%30)
 circfill(9+age%110,84,4,11)
 circfill(9+2*flr(age%110/2),99,4,10)
end

panels={display,swatches,swatches,mapping,shapes,spokes,patterns,sprites,tiles,glyphs,numbers,randoms,memory,language,controls,sound,song,timing,curves,lettering,bits,tables,system,sweeps,arcade}

function enter(n)
 if page==17 or page==#names then music(-1) end
 if page==#names then sfx(-1,1) end
 sfx(-1,0)
 page=n
 age=0
end

function _update60()
 local toggle=btn(4) and not was_o
 was_o=btn(4)
 -- Left from flight uses normal navigation so the last panel starts at age 0.
 if page>#names and not btnp(0) then fly() return end
 if page==15 and hold then
  if not (btn(4) and btn(5)) then return end
  hold=false
  enter(16)
  age=-1
  ignore_keys=true
 end
 if ignore_keys then
  ignore_keys=btn(4) or btn(5)
  toggle=false
 end
 if not ignore_keys and btnp(5) then enter(#names+1) fly() return end
 if toggle then hold=not hold end
 if btnp(0) then enter(max(1,page-1))
 elseif btnp(1) or (age>=119 and not hold) then enter(page+1)
 elseif not hold or age<0 then age+=1
 else return
 end
 if page>#names then fly() return end
 if page==16 and age%15==0 then
  wave=flr(age/15)
  ping(33)
 elseif page==17 then
  if age==0 then
   for i=0,31 do
    poke(0x3244+2*i,28+i%4*6,8)
    poke(0x3288+2*i,16+i%3*5,6)
   end
   poke(0x3285,2,0,0)
   poke(0x32c9,2,0,0)
   poke(0x3100,129,130,64,64)
   music(0)
  elseif age==99 then music(-1,300) end
 elseif page==23 and age==0 then
  camera(7,8)
  reset()
  channel=sfx(12,2)
  sfx(-1,2)
 elseif page==#names-1 then play_sweeps()
 elseif page==#names then play_arcade()
 end
end

function _draw()
 pal()
 cls(1)
 if page>#names then game() return end
 rectfill(0,0,127,10,2)
 print('signal / '..names[page],4,3,7)
 print(page..'/'..#names,103,3,10)
 row=0
 panels[page]()
 if page==15 and hold then
  print('o+x next',45,119,6)
 else
  print('< > page  o '..(hold and 'auto' or 'hold')..'  x fly',6,119,6)
 end
 line(3,126,3+age,126,11)
end
