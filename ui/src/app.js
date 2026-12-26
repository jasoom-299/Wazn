"use strict";
/* ---------- bridge ---------- */
const native=!!window.ipc;
const key=new URLSearchParams(location.search).get("k")||"";
function send(o){
  const s=JSON.stringify(o);
  if(native) window.ipc.postMessage(s);
  else fetch("/cmd?k="+key,{method:"POST",body:s}).catch(()=>{});
}
const url=(kind,name,v)=>`/${kind}/${encodeURIComponent(name)}?${native?"":"k="+key+"&"}v=${v||0}`;
window.onerror=(m,f,l)=>send({cmd:"log",text:`${m} @${l}`});

/* ---------- state ---------- */
let S=null, C=null, page="mixer", fxChan="game", band=-1, drag=false, later=false, typing=0;
const L={apps:[],clips:null,meters:{c:[0,0,0,0]},trial:{state:0},only:""};
const IDS=["game","chat","media","aux"];
const t=(k,v)=>{let s=(TEXT[C?C.lang:"ar"]||TEXT.ar)[k]??TEXT.en[k]??k;if(v)for(const n in v)s=s.replace("{"+n+"}",()=>/[A-Za-z]/.test(v[n])?"\u2068"+v[n]+"\u2069":v[n]);return s};
const get=p=>p.split(".").reduce((o,k)=>o?.[k],C);
function put(p,v){const a=p.split("."),k=a.pop();a.reduce((o,k)=>o[k],C)[k]=v}
function set(p,v,redraw=true){put(p,v);wake(p);send({cmd:"set",path:p,value:v});if(redraw)draw()}
/* touching any effect means you want to hear it */
function wake(p){
  const m=p.match(/^channels\.(\d)\.fx\.(?!on$)/);if(!m||C.channels[m[1]].fx.on||!canFx())return;
  put(`channels.${m[1]}.fx.on`,true);send({cmd:"set",path:`channels.${m[1]}.fx.on`,value:true});toast(t("fx_new"),6000);
}
const ci=id=>C.channels.findIndex(c=>c.id===id);
const chName=id=>C.channels[ci(id)]?.name||t(id);
const appName=a=>a.exe==="#system"?t("system"):a.name;

/* ---------- tiny DOM helper ---------- */
function h(tag,a,...kids){
  const e=document.createElement(tag);
  for(const k in a||{}){
    const v=a[k];
    if(v==null||v===false)continue;
    if(k==="class")e.className=v;
    else if(k==="style")e.style.cssText=v;
    else if(k.startsWith("on"))e.addEventListener(k.slice(2),v);
    else if(k in e&&k!=="list"&&typeof v!=="string")e[k]=v;
    else e.setAttribute(k,v===true?"":v);
  }
  for(const c of kids.flat(9))if(c!=null&&c!==false)e.append(c.nodeType?c:String(c));
  return e;
}
const P={
  spk:"M4 9v6h4l5 4V5L8 9H4zM16.5 8.5a5 5 0 0 1 0 7",off:"M4 9v6h4l5 4V5L8 9H4zM17 9.5l5 5M22 9.5l-5 5",
  mic:"M12 3a3 3 0 0 0-3 3v5a3 3 0 0 0 6 0V6a3 3 0 0 0-3-3zM6 11a6 6 0 0 0 12 0M12 17v4",micoff:"M9 6a3 3 0 0 1 6 0v5M9 9v2a3 3 0 0 0 4.5 2.6M6 11a6 6 0 0 0 9.5 4.8M18 11v1M12 17v4M4 4l16 16",
  game:"M7.500 7.500h9a4 4 0 0 1 3.900 3.200l.9 4.600a2.300 2.300 0 0 1-4.200 1.600L15.500 14.500h-7l-1.600 2.400a2.300 2.300 0 0 1-4.200-1.600l.9-4.600a4 4 0 0 1 3.900-3.200zM8.500 9.700v2.600M7.200 11h2.600M15 11h.01M17 11h.01",
  chat:"M5 5h14a1.500 1.500 0 0 1 1.500 1.500v8A1.500 1.500 0 0 1 19 16h-7.500L7 20v-4H5a1.500 1.500 0 0 1-1.500-1.500v-8A1.500 1.500 0 0 1 5 5z",
  media:"M9 17.500V6l10-2v11.500M9 17.500a2.500 2.500 0 1 1-5 0 2.500 2.500 0 0 1 5 0zM19 15.500a2.500 2.500 0 1 1-5 0 2.500 2.500 0 0 1 5 0z",
  aux:"M12 4l8 4-8 4-8-4 8-4zM4 12l8 4 8-4M4 16l8 4 8-4",
  phones:"M4.500 14.500V12a7.500 7.500 0 0 1 15 0v2.500M4.500 14h2.700v5.500H6A1.500 1.500 0 0 1 4.500 18zM19.500 14h-2.700v5.500H18a1.500 1.500 0 0 0 1.500-1.500z",
  mixer:"M6 4v7M6 15v5M12 4v3M12 11v9M18 4v9M18 17v3M4 13h4M10 9h4M16 15h4",
  fx:"M4 20L14 10M14.500 3.500l.9 2.100 2.100.9-2.100.9-.9 2.100-.9-2.100-2.100-.9 2.100-.9zM19 11.500l.7 1.800 1.800.7-1.800.7-.7 1.800-.7-1.800-1.800-.7 1.800-.7z",
  sounds:"M4.500 4.500h6v6h-6zM13.500 4.500h6v6h-6zM4.500 13.500h6v6h-6zM13.500 13.500h6v6h-6z",
  clips:"M4 6.500h10.500v11H4zM14.500 11l5.500-3.500v9L14.500 13",
  settings:"M12 9a3 3 0 1 0 0 6 3 3 0 0 0 0-6zM12 3.500V6M12 18v2.500M3.500 12H6M18 12h2.500M6 6l1.700 1.700M16.300 16.300L18 18M18 6l-1.700 1.700M7.700 16.300L6 18",
  dots:"M5.500 12h.01M12 12h.01M18.500 12h.01",play:"M8 5.500l10.500 6.500L8 18.500z",stop:"M7 7h10v10H7z",plus:"M12 5.500v13M5.500 12h13",
  s_daily:"M12 8a4 4 0 1 0 0 8 4 4 0 0 0 0-8zM12 3v2M12 19v2M3 12h2M19 12h2M5.600 5.600L7 7M17 17l1.400 1.400M18.400 5.600L17 7M7 17l-1.400 1.400",
  s_keys:"M3.500 7h17v10h-17zM7 10.500h.01M10.300 10.500h.01M13.700 10.500h.01M17 10.500h.01M8 13.800h8",
  s_fan:"M12 10.500a1.500 1.500 0 1 0 0 3 1.500 1.500 0 0 0 0-3zM12 10.500c-1.500-3 0-6 2.500-6s2.500 4-1 6.300M13.500 12c3-1.500 6 0 6 2.500s-4 2.500-6.300-1M12 13.500c1.500 3 0 6-2.500 6s-2.500-4 1-6.300M10.500 12c-3 1.500-6 0-6-2.500s4-2.500 6.300 1",
  s_crowd:"M9 5.500a3 3 0 1 0 0 6 3 3 0 0 0 0-6zM3.500 19c0-3 2.500-5 5.500-5s5.500 2 5.500 5M16 6a2.700 2.700 0 0 1 0 5.200M17.500 14.300c2 .6 3.200 2.300 3.200 4.700",
  s_stream:"M12 10a2 2 0 1 0 0 4 2 2 0 0 0 0-4zM8 16a5.500 5.500 0 0 1 0-8M16 8a5.500 5.500 0 0 1 0 8M5 19a10 10 0 0 1 0-14M19 5a10 10 0 0 1 0 14",
  s_light:"M13 3.500L6 13h5l-1 7.500L18 10.500h-5.500z",s_off:"M4 12h16",mine:"M12 4.500l2.300 4.700 5.200.7-3.800 3.600.9 5.100-4.600-2.400-4.600 2.400.9-5.100L4.500 9.900l5.200-.7z"
};
const icon=n=>{const s=document.createElementNS("http://www.w3.org/2000/svg","svg");s.setAttribute("viewBox","0 0 24 24");s.setAttribute("class",n==="dots"?"i fat":"i");const p=document.createElementNS(s.namespaceURI,"path");p.setAttribute("d",P[n]);s.append(p);return s};
const sw=(p,label,after)=>{const on=!!get(p);return h("button",{class:"sw",role:"switch","aria-checked":String(on),"aria-label":label,onclick:()=>{set(p,!on);after&&after(!on)}})};
const btn=(label,fn,cls="")=>h("button",{class:"btn "+cls,onclick:fn},label);
const seg=(p,opts,onset)=>h("div",{class:"seg",role:"group"},opts.map(([v,l,tip])=>h("button",{"aria-pressed":String(get(p)===v),title:tip,onclick:()=>onset?onset(v):set(p,v)},l)));
function pick(cur,opts,on,label,ltr){
  const e=h("select",{"aria-label":label,dir:ltr?"ltr":null,onchange:()=>on(e.value)},opts.map(([v,l])=>h("option",{value:String(v),selected:String(v)===String(cur)},l)));
  return e;
}
/* a labelled slider that writes to a settings path */
function slide(p,label,min,max,unit,o={}){
  const val=h("span",{class:"num"}), step=o.step||1;
  const show=v=>{val.textContent=(o.fmt?o.fmt(v):(step<1?(+v).toFixed(1):Math.round(v)))+(unit?" "+unit:"");i.style.setProperty("--p",(v-min)/(max-min)*100+"%")};
  const i=h("input",{type:"range",min:String(min),max:String(max),step:String(step),"aria-label":label,disabled:!!o.disabled,
    oninput:()=>{drag=true;const v=+i.value;put(p,v);wake(p);show(v);throttle(p,v);o.live&&o.live(v)},
    onchange:()=>{drag=false;set(p,+i.value,!!o.redraw);flush()},
    ondblclick:()=>{const d=p.split(".").reduce((x,k)=>x?.[k],S.defaults);if(d!=null){set(p,d)}}});
  i.value=get(p);show(+get(p));
  return h("div",{class:"slide"},h("label",{},label),val,i);
}
const wait={};
function throttle(p,v){
  if(wait[p]){wait[p].v=v;return}
  send({cmd:"set",path:p,value:v});
  wait[p]={v:undefined};
  setTimeout(()=>{const w=wait[p];delete wait[p];if(w.v!==undefined)send({cmd:"set",path:p,value:w.v})},35);
}
function flush(){if(later){later=false;draw()}}

/* ---------- vertical fader: the heart of the desk ---------- */
const meters=[];
function fader({value,max=1,label,vu,on,done,reset,text,small}){
  const slot=h("div",{class:"slot"},h("div",{class:"lit"})),cap=h("div",{class:"cap"}),m=h("i"),val=h("div",{class:"val num"});
  let v=value;
  const paint=()=>{const f=v/max;cap.style.bottom=`calc(15px + ${f} * (100% - 30px))`;slot.firstChild.style.height=f*100+"%";val.textContent=text?text(v):Math.round(v*100);el.setAttribute("aria-valuenow",Math.round(v*100))};
  const move=n=>{v=Math.min(max,Math.max(0,n));paint();on(v)};
  const el=h("div",{class:"fader"+(small?" small-cap":""),role:"slider",tabindex:"0","aria-label":label,"aria-orientation":"vertical","aria-valuemin":"0","aria-valuemax":String(max*100),
    onpointerdown:e=>{
      if(e.button)return;el.setPointerCapture(e.pointerId);drag=true;
      const r=el.getBoundingClientRect(),span=r.height-30,at=y=>(1-(y-r.top-15)/span)*max;
      // grabbing the cap keeps it under the finger, touching the track jumps there
      const off=Math.abs(at(e.clientY)-v)*span/max<17?v-at(e.clientY):0;
      move(at(e.clientY)+off);
      const mv=e=>move(at(e.clientY)+off),up=()=>{el.removeEventListener("pointermove",mv);drag=false;done&&done(v);flush()};
      el.addEventListener("pointermove",mv);el.addEventListener("lostpointercapture",up,{once:true});
    },
    ondblclick:()=>{if(reset!=null){move(reset);done&&done(v)}},
    onwheel:e=>{e.preventDefault();move(v-Math.sign(e.deltaY)*.02)},
    onkeydown:e=>{const d={ArrowUp:.02,ArrowRight:.02,ArrowDown:-.02,ArrowLeft:-.02,PageUp:.1,PageDown:-.1}[e.key];if(d){e.preventDefault();move(v+d)}else if(e.key==="Home"){e.preventDefault();move(max)}else if(e.key==="End"){e.preventDefault();move(0)}},
  },slot,[0,.25,.5,.75,1].map(k=>h("div",{class:"tick",style:`bottom:calc(15px + ${k} * (100% - 30px))`})),vu?h("div",{class:"vu"},m):null,cap);
  if(vu)meters.push({el:m,f:vu,l:0});
  paint();
  return[el,val];
}
const level=x=>x<=0.0011?0:Math.min(1,Math.max(0,1+20*Math.log10(x)/54));
let sunk=0;
// writing the same words again would still make the page work
const say=(el,s)=>{if(el.said!==s)el.textContent=el.said=s};
function paintMeters(){
  const m=L.meters,now=performance.now(),sink=Math.min(.3,(now-sunk)/1000)*1.1;sunk=now;
  for(const k of meters){
    const x=level(k.f(m)||0);k.l=x>k.l?x:Math.max(x,k.l-sink);
    // only moves that can be seen, and only by sliding: the page itself is never painted again
    const s=Math.round(k.l*200)/200;if(s===k.s)continue;k.s=s;
    k.el.style.transform=k.bar?`scaleX(${s})`:`translateY(${-s*100}%)`;
  }
  for(const f of ticks)f(m);
}
const ticks=[];
const hbar=(f,label)=>{const i=h("i");meters.push({el:i,f,l:0,bar:1});return h("div",{class:"hbar",role:"img","aria-label":label},i)};

/* ---------- facts ---------- */
const sys=()=>S.system||{};
const cable=()=>sys().voice_out;
const isCable=n=>/cable/i.test(n)&&/input/i.test(n);
const canFx=()=>!!sys().parking&&sys().routing_ok!==false;
function heard(){
  if(!cable()||!C.voice_on)return null;
  const a=[];
  if(!C.mic.mute)a.push(t("hear_voice"));
  if(C.stream.on&&(!C.mic.mute||C.stream.through_mute))for(const c of C.channels)if(c.share&&c.share_vol>0)a.push(chName(c.id));
  return a;
}
function list(a){return a.length<2?a.join(""):a.slice(0,-1).join(C.lang==="ar"?"، ":", ")+t("and")+a.at(-1)}

/* ---------- frame ---------- */
const app=document.body,root_=h("div",{id:"root"});app.append(root_);
const PAGES=["mixer","mic","fx","sounds","clips","settings"];
function shell(){
  const nav=h("nav",{},PAGES.map(p=>h("button",{"aria-current":page===p?"page":null,onclick:()=>go(p)},icon(p),h("span",{},t(p)))));
  const a=heard(),off=C.mic.mute;
  const live=h("div",{class:"hear"},a?h("span",{class:"cut txt"},t("hear_now")," ",h("b",{},a.length?list(a):t("hear_none"))):h("span",{class:"cut txt"},t("hear_nocable")),
    h("button",{class:"talk"+(off?" off":""),"aria-pressed":String(off),title:off?t("unmute"):t("mute"),"aria-label":(off?t("unmute"):t("mute"))+" "+t("mic"),onclick:()=>send({cmd:"action",name:"mute"})},icon(off?"micoff":"mic"),h("span",{class:"bar"},hbarRaw(m=>m.f))));
  return h("header",{},h("div",{class:"mark"},t("name")),nav,live);
}
function hbarRaw(f){const i=h("i");meters.push({el:i,f,l:0,bar:1});return i}
function notes(){
  const n=[],s=sys();
  if(!s.outs)return n;
  const def=s.outs.find(d=>d.default);
  if(def&&isCable(def.name)&&s.outs.length>1)n.push([t("cable_default"),t("open_sound"),()=>send({cmd:"open",what:"sound"})]);
  if(!s.mics?.some(m=>!/cable/i.test(m.name)))n.push([t("no_mic"),t("open_privacy"),()=>send({cmd:"open",what:"mic_privacy"})]);
  else if(!cable())n.push([t("no_cable"),t("how"),welcome]);
  if(s.taps_failed?.length)n.push([t("taps",{x:s.taps_failed.join(", ")})]);
  return n.slice(0,2);
}
function go(p){page=p;band=-1;send({cmd:"page",name:p});draw()}
/* news from the program must not close a list that is open or wipe a number being typed */
const busyHands=()=>drag||Date.now()<typing;
addEventListener("pointerdown",e=>{typing=e.target.closest?.("select")?Date.now()+15000:typing},true);
addEventListener("input",e=>{if(e.target.matches("input[type=text],input[type=number]"))typing=Date.now()+15000},true);
const handsOff=()=>{typing=0;setTimeout(flush,0)};
addEventListener("change",handsOff,true);addEventListener("focusout",e=>{if(e.target.matches?.("select,input"))handsOff()},true);
function news(){if(busyHands())later=true;else draw()}
function draw(){
  if(!C)return;
  if(drag){later=true;return}
  const root=document.documentElement;
  root.lang=C.lang;root.dir=C.lang==="ar"?"rtl":"ltr";
  root.classList.toggle("light",C.general.theme==="light"||(C.general.theme==="auto"&&!matchMedia("(prefers-color-scheme: dark)").matches));
  const keep=[...document.querySelectorAll("[data-keep]")].map(e=>[e.dataset.keep,e.scrollTop]);
  const f=document.activeElement,fl=f&&root_.contains(f)?f.getAttribute("aria-label"):null;
  meters.length=0;ticks.length=0;
  const main=h("main",{},{mixer,mic,fx,sounds,clips,settings}[page]());
  root_.replaceChildren(shell(),h("div",{},notes().map(([x,b,f])=>h("div",{class:"note"},h("span",{class:"grow"},x),b?btn(b,f):null))),main);
  for(const[k,y]of keep){const e=document.querySelector(`[data-keep="${k}"]`);if(e)e.scrollTop=y}
  if(page==="sounds")paintPads(L.meters.pl||[]);else pads.clear();
  if(fl)root_.querySelector(`[aria-label="${CSS.escape(fl)}"]`)?.focus({preventScroll:true,focusVisible:false});
  paintMeters();
}

/* ---------- mixer ---------- */
function mixer(){
  const strips=[micStrip(),...IDS.map(strip),masterStrip()];
  return h("div",{class:"page flush"},h("div",{class:"desk"},strips),foot());
}
function plate(ic,label,muted,onmute,more){
  return h("div",{class:"plate"+(muted?" muted":"")},icon(ic),h("strong",{class:"cut"},label),
    more?h("button",{class:"mute","aria-label":t("more")+" "+label,title:t("more"),onclick:more},icon("dots")):null,
    h("button",{class:"mute","aria-pressed":String(muted),title:muted?t("unmute"):t("mute"),"aria-label":(muted?t("unmute"):t("mute"))+" "+label,onclick:onmute},icon(muted?(ic==="mic"?"micoff":"off"):ic==="mic"?"mic":"spk")));
}
function lane(who,f,off){return h("div",{class:"lane"+(off?" off":"")},h("div",{class:"who"},who),f)}
function micStrip(){
  const b0=C.mic.boost,on=[C.mic.ai.on&&t("ai"),C.mic.nr.on&&t("nr"),C.mic.gate.on&&t("gate"),C.mic.comp.on&&t("comp"),C.mic.eq.on&&t("eq")].filter(Boolean);
  return h("section",{class:"strip",style:"--c:var(--mic)"},
    plate("mic",t("mic"),C.mic.mute,()=>send({cmd:"action",name:"mute"})),
    h("div",{class:"faders"},
      lane([t("me"),sw("monitor.on",t("listen_self"))],fader({value:C.monitor.vol,label:t("listen_self"),on:v=>{put("monitor.vol",v);throttle("monitor.vol",v)},reset:.7}),!C.monitor.on),
      lane(t("friends"),fader({value:dbTo(b0),small:1,label:t("boost"),text:v=>{const d=Math.round(toDb(v));return(d>0?"+":"")+d+" dB"},vu:m=>m.o,on:v=>{const d=toDb(v);put("mic.boost",d);throttle("mic.boost",d)},reset:.75}),C.mic.mute)),
    h("div",{class:"apps"},h("div",{class:"empty"},h("div",{class:"cut ink side",title:micName()},micName()),h("div",{},on.join(C.lang==="ar"?"، ":", ")||t("no_fx")))),
    h("button",{class:"btn fx on",onclick:()=>go("mic")},t("mic_fx"),h("span",{class:"st"})));
}
/* the voice fader works in dB: 75 on the fader is 0 dB, the top is +12 dB */
const dbTo=d=>d>=0?.75+d/12*.25:Math.max(0,.75+d/40*.75), toDb=v=>v>=.75?(v-.75)/.25*12:(v-.75)/.75*40;
function micName(){const s=sys(),d=s.mics?.find(m=>m.id===(s.mic_id||C.mic_device))||s.mics?.find(m=>m.default);return d?.name||t("not_found")}
function strip(id){
  const i=ci(id),c=C.channels[i],mine=L.apps.filter(a=>a.channel===id),p="channels."+i+".",fxOn=c.fx.on&&canFx();
  const cable_=!!cable(),open=c.share&&C.stream.on&&cable_,other=c.out&&sys().outs?.find(d=>d.id===c.out);
  const el=h("section",{class:"strip",style:`--c:var(--${id})`,
    ondragover:e=>{e.preventDefault();el.classList.add("over")},ondragleave:e=>{if(!el.contains(e.relatedTarget))el.classList.remove("over")},
    ondrop:e=>{e.preventDefault();drag=false;later=false;el.classList.remove("over");const x=e.dataTransfer.getData("text/plain");if(L.apps.some(a=>a.exe===x))place(x,id)}},
    plate(id,chName(id),c.mute,()=>set(p+"mute",!c.mute),e=>chanMenu(e,id)),
    h("div",{class:"faders"},
      lane(t("me"),fader({value:c.vol,label:chName(id)+" "+t("me"),vu:m=>m.c[i],on:v=>{put(p+"vol",v);throttle(p+"vol",v)},reset:1}),c.mute),
      lane([t("friends"),shareSw(id,i,c)],fader({value:c.share_vol,small:1,label:chName(id)+" "+t("friends"),vu:m=>open?m.c[i]*c.share_vol:0,on:v=>{put(p+"share_vol",v);throttle(p+"share_vol",v)},reset:.6}),!open)),
    h("div",{class:"apps","data-keep":"apps"+id},mine.length?mine.map(a=>appRow(a)):h("div",{class:"empty"},L.apps.length?t("drop"):id==="game"?t("drop_first"):t("drop"))),
    other?h("div",{class:"small soft cut side goes",title:other.name},icon("phones"),h("span",{class:"cut"},other.name)):null,
    h("button",{class:"btn fx"+(fxOn?" on":""),onclick:()=>{fxChan=id;go("fx")}},h("span",{class:"cut"},fxOn?fxLabel(c.fx,id):t("fx_off")),h("span",{class:"st"})));
  return el;
}
/* what the effects of a channel are, in a word */
function fxLabel(f,who){
  const e=f.eq.on&&f.eq.preset!=="flat"?(f.eq.preset==="custom"?t("custom"):eqName(f.eq.preset)):null;
  return e||(f.smart.on?t("smart"):f.spatial.on?t("spatial"):f.denoise&&who==="chat"?t("denoise"):t("fx_on"));
}
const eqName=id=>{const m=C.presets.find(p=>p.id===id);if(m)return m.name;const e=S.presets.eq.find(p=>p.id===id);return e?(C.lang==="ar"?e.ar:e.en):t("custom")};
/* everything about one channel that is not needed every day */
function chanMenu(e,id){
  const i=ci(id),p=`channels.${i}.`,c=C.channels[i],outs=(sys().outs||[]).filter(d=>!isCable(d.name)&&d.id!==sys().parking?.id);
  menu(e,[{l:t("rename"),f:()=>nameDialog(t("rename"),c.name,t(id),v=>set(p+"name",v))},{l:t("fx_off"),f:()=>{fxChan=id;go("fx")}},null,{h:t("plays_on")},
    {l:t("same_hp"),on:!c.out,f:()=>set(p+"out","")},...outs.map(d=>({l:d.name,on:c.out===d.id,f:()=>set(p+"out",d.id)}))],chName(id));
}
function nameDialog(title,val,hint,ok){
  const n=h("input",{type:"text",maxlength:"28",placeholder:hint,"aria-label":title,style:"width:100%"});n.value=val||"";
  const go=()=>{d.close();ok(n.value.trim())};n.onkeydown=e=>{if(e.key==="Enter")go()};
  const d=dialog(h("h1",{style:"margin-bottom:14px"},title),n,h("div",{class:"row",style:"margin-top:18px"},btn(t("save"),go,"main"),btn(t("cancel"),()=>d.close())));n.select();
}
function shareSw(id,i,c){
  return h("button",{class:"sw",role:"switch",style:`--c:var(--${id})`,"aria-checked":String(c.share),"aria-label":t("friends")+": "+chName(id),onclick:()=>{
    if(!cable()&&!c.share)return welcome();
    set(`channels.${i}.share`,!c.share);
    if(!c.share)return;
    if(!C.stream.on)set("stream.on",true);
    if(id==="chat")toast(t("echo_warn"),6000);
  }});
}
function appRow(a){
  const id=a.channel,nm=appName(a),v=Math.round(a.vol*100);
  return h("div",{class:"app"+(a.active?" live":"")+(a.muted?" mut":""),style:`--c:var(--${id})`,draggable:"true",tabindex:"0",role:"button","aria-label":nm,title:nm+(a.exe[0]==="#"?"":"\n"+a.exe),
    ondragend:()=>{drag=false;flush()},ondragstart:e=>{drag=true;e.dataTransfer.setData("text/plain",a.exe);e.dataTransfer.effectAllowed="move"},
    onclick:e=>appMenu(e,a),onkeydown:e=>{if(e.key==="Enter"||e.key===" "){e.preventDefault();appMenu(e,a)}}},
    a.icon?h("img",{src:a.icon,alt:"",draggable:"false"}):h("span",{class:"noi"},a.exe==="#system"?icon("spk"):nm[0].toUpperCase()),h("span",{class:"cut grow side"},nm),v<100||a.muted?h("span",{class:"num pc"},a.muted?"0":v):null,h("span",{class:"dot"}));
}
const place=(exe,ch)=>{const a=L.apps.find(a=>a.exe===exe);if(a&&ch)a.channel=ch;const k=exe.replaceAll(".","%2E");if(ch)C.apps[exe]=ch;else delete C.apps[exe];send({cmd:"set",path:"apps."+k,value:ch});draw()};
function appMenu(e,a){
  menu(e,[...IDS.map(id=>({l:chName(id),c:`var(--${id})`,on:a.channel===id,f:()=>place(a.exe,id)})),null,{l:t("leave"),on:a.channel==="none",f:()=>place(a.exe,"none")},{l:t("auto"),f:()=>place(a.exe,null)},null,{l:a.muted?t("unmute"):t("mute"),f:()=>{a.muted=!a.muted;send({cmd:"app",exe:a.exe,mute:a.muted});draw()}}],appName(a),appVol(a));
}
function appVol(a){
  const n=h("span",{class:"num small"}),i=h("input",{type:"range",min:"0",max:"100","aria-label":appName(a),style:"--c2:var(--ink)",oninput:()=>{a.vol=i.value/100;p();if(!appVol.w)appVol.w=setTimeout(()=>{appVol.w=0;send({cmd:"app",exe:a.exe,vol:a.vol})},40)}});
  const p=()=>{n.textContent=Math.round(a.vol*100);i.style.setProperty("--p",a.vol*100+"%")};i.value=a.vol*100;p();
  return h("div",{style:"padding:6px 11px 2px"},h("div",{class:"row"},h("strong",{class:"cut grow side"},appName(a)),n),i);
}
let masterFader=null;
function masterStrip(){
  const s=sys(),hid=L.apps.filter(a=>a.channel==="none"),outs=(s.outs||[]).filter(d=>!isCable(d.name)&&d.id!==s.parking?.id);
  return h("section",{class:"strip all",style:"--c:var(--ink)"},
    plate("phones",t("master"),!!s.master_mute,()=>{s.master_mute=!s.master_mute;send({cmd:"master",mute:s.master_mute});draw()}),
    h("div",{class:"faders one"},lane(t("me"),fader({value:s.master??1,label:t("master"),on:v=>{s.master=v;send({cmd:"master",vol:v})}}),s.master_mute)),
    h("div",{class:"apps out"},h("label",{class:"small soft",for:"hp"},t("d_hp")),
      h("div",{},pick(C.headphones,[["",outs.find(d=>d.default)?.name||t("auto_dev")],...outs.filter(d=>!d.default||d.id===C.headphones).map(d=>[d.id,d.name])],v=>set("headphones",v),t("d_hp"),1)),
      hid.length?h("button",{class:"link small",title:t("hidden_apps"),onclick:e=>menu(e,hid.map(a=>({l:appName(a),f:()=>setTimeout(()=>appMenu(e,a),0)})),t("hidden_apps"))},t("hidden_n",{x:hid.length})):null),
    h("button",{class:"btn fx",onclick:()=>go("settings")},h("span",{class:"cut"},t("devices"))));
}
function foot(){
  const r=h("input",{type:"range",class:"mid",min:"-100",max:"100",step:"1","aria-label":t("chatmix"),style:"--c2:var(--ink)",oninput:()=>{drag=true;const v=Math.abs(+r.value)<5?0:+r.value;put("chatmix",v);throttle("chatmix",v)},onchange:()=>{drag=false;if(C.chatmix===0)r.value=0;flush()},ondblclick:()=>set("chatmix",0)});
  r.value=C.chatmix;
  return h("div",{class:"foot"},
    h("div",{},h("div",{class:"row",style:"margin-bottom:4px"},h("h2",{class:"grow"},t("chatmix")),C.chatmix?h("button",{class:"link small",onclick:()=>set("chatmix",0)},t("chatmix_mid")):null),
      h("div",{class:"mix"},h("span",{class:"end",style:"--c:var(--game)"},icon("game"),chName("game")),r,h("span",{class:"end",style:"--c:var(--chat)"},chName("chat"),icon("chat")))),
    h("div",{},h("div",{class:"row"},h("h2",{class:"grow"},t("stream")),sw("stream.on",t("stream"))),h("p",{class:"small soft",style:"margin-top:5px"},t("stream_h"))),
    h("div",{},h("div",{class:"row",style:"margin-bottom:7px",title:t("duck_h")},h("span",{class:"grow"},t("duck")),C.stream.duck?h("div",{style:"width:110px"},plainSlide("stream.duck_amount",t("duck"),10,100)):null,sw("stream.duck",t("duck"))),
      h("div",{class:"row"},h("span",{class:"grow"},t("through")),sw("stream.through_mute",t("through")))));
}
function plainSlide(p,label,min,max){const s=slide(p,label,min,max,"");return s.lastChild}

/* ---------- microphone ---------- */
function mic(){
  const m=C.mic,s=sys(),cur=currentSetup();
  const thr=h("u");let was="";ticks.push(x=>{const s=m.gate.on?level(10**(x.gt/20))*100+"%":"";if(s===was)return;was=s;thr.style.insetInlineStart=s;thr.style.display=s?"":"none"});
  const gs=h("span",{class:"small soft"});ticks.push(x=>say(gs,m.gate.on&&x.mic?t(x.go?"gate_open":"gate_shut"):""));
  const gr=h("span",{class:"small soft"});ticks.push(x=>say(gr,m.comp.on&&x.gr>.4?t("reducing",{x:x.gr.toFixed(0)}):""));
  const hits=h("p",{class:"small soft",style:"min-height:20px"});ticks.push(x=>say(hits,m.nr.on&&m.nr.impact>0&&x.h?t("hits",{x:x.h}):""));
  const cost=Math.max(.5,Math.round(10/S.cores*2)/2);
  const inBar=hbar(x=>x.i,t("input"));inBar.append(thr);
  return h("div",{class:"page",style:"--c:var(--mic)","data-keep":"mic"},
    h("div",{class:"mictop"},
      h("section",{class:"card micin"},
        h("div",{class:"row"},icon("mic"),pick(C.mic_device,[["",t("dev_default")],...(s.mics||[]).map(d=>[d.id,d.name]),...(C.mic_device&&!s.mics?.some(d=>d.id===C.mic_device)?[[C.mic_device,t("not_found")]]:[])],v=>set("mic_device",v),t("device"),!!C.mic_device)),
        h("div",{class:"levels"},h("span",{class:"soft"},t("input")),inBar,h("span",{class:"soft"},t("output")),hbar(x=>x.o,t("output"))),
        h("div",{class:"row wrap",style:"gap:10px 22px"},h("div",{style:"flex:1 1 170px"},slide("mic.gain",t("gain"),-20,30,"dB")),
          h("label",{class:"row"},t("listen_self"),sw("monitor.on",t("listen_self"))))),
      trialCard()),
    h("div",{class:"setups",role:"group","aria-label":t("setups")},[...S.presets.mic,...C.presets.filter(p=>p.kind==="mic").map(p=>({id:p.id,ar:p.name,en:p.name,mine:p}))].map(p=>
      h("button",{"aria-pressed":String(cur===p.id),onclick:()=>applySetup(p),oncontextmenu:p.mine?e=>{e.preventDefault();menu(e,[{l:t("delete"),bad:1,f:()=>dropPreset(p.id)}],p.ar)}:null},icon(p.mine?"mine":P[p.id]?p.id:"mine"),h("span",{class:"grow"},h("strong",{},C.lang==="ar"?p.ar:p.en),h("span",{class:"small soft"},p.mine?t("mine_h"):C.lang==="ar"?p.ar_note:p.en_note))))),
    h("div",{class:"rack"},
      unit("mic.ai.on",t("ai"),null,
        h("div",{style:"margin-bottom:8px"},seg("mic.ai.mode",[["light",t("ai_light")],["ultra",t("ai_ultra")]])),
        slide("mic.ai.strength",t("strength"),0,100,"%"),
        h("p",{class:"small soft"},m.ai.mode==="ultra"?t("ai_ultra_h",{x:cost}):t("ai_light_h"))),
      unit("mic.nr.on",t("nr"),null,slide("mic.nr.background",t("background"),0,100,"%"),slide("mic.nr.impact",t("impact"),0,100,"%",{disabled:!m.ai.on}),m.ai.on?hits:h("p",{class:"small soft"},t("impact_ai"))),
      unit("mic.gate.on",t("gate"),gs,
        h("div",{class:"row",style:"margin-bottom:8px;min-height:28px"},h("span",{class:"grow small soft"},t("gate_auto")),sw("mic.gate.auto",t("gate_auto"))),
        slide("mic.gate.threshold",t("threshold"),-80,-10,"dB",{disabled:m.gate.auto}),slide("mic.gate.depth",t("depth"),6,80,"dB"),slide("mic.gate.hold",t("hold"),0,600,"ms",{step:10})),
      unit("mic.comp.on",t("comp"),gr,
        h("div",{class:"row",style:"margin-bottom:8px;min-height:28px"},h("span",{class:"grow small soft"},t("manual")),sw("mic.comp.manual",t("manual"))),
        m.comp.manual?[slide("mic.comp.threshold",t("threshold"),-50,0,"dB"),slide("mic.comp.ratio",t("ratio"),1,12,":1",{step:.5}),slide("mic.comp.attack",t("attack"),1,80,"ms"),slide("mic.comp.release",t("release"),30,600,"ms",{step:10}),slide("mic.comp.makeup",t("makeup"),0,18,"dB",{step:.5})]:slide("mic.comp.amount",t("amount"),0,100,"%"))),
    eqPanel("mic.eq","mic",true));
}
/* ---------- microphone trial: speak, then hear it as friends would ---------- */
let trialEl=null,trialRun=0;
const tryIt=what=>send({cmd:"try",do:what});
function trialCard(){trialEl=h("section",{class:"card trial"});paintTrial();return trialEl}
function paintTrial(){
  if(!trialEl)return;
  const T=L.trial,st=T.state,bar=h("i"),line=h("div",{class:"hbar"},bar);
  trialRun=0;trialBar=st===1||st>2?bar:null;
  const quiet=T.voice-T.room<9||T.voice<-62,hot=T.peak>-1.5;
  // aim: speech around -20 dB after the input gain
  const want=Math.round(Math.max(-20,Math.min(30,-20-T.voice))),off=Math.abs(want-C.mic.gain)>2.5;
  let body;
  if(st===1)body=[h("div",{class:"row"},h("h2",{class:"grow"},t("try_rec")),btn(t("stop"),()=>tryIt("end"),"main")),line,h("p",{class:"small soft"},t("try_say"))];
  else if(st>=2)body=[h("div",{class:"row"},h("h2",{class:"grow"},t("try_t")),h("button",{class:"link small",onclick:()=>tryIt("record")},t("try_again")),h("button",{class:"link small",onclick:()=>tryIt("end")},t("close"))),
    h("div",{class:"ab",role:"group"},[["before",3],["after",4]].map(([k,n])=>h("button",{"aria-pressed":String(st===n),onclick:()=>tryIt(st===n?"pause":k)},icon(st===n?"stop":"play"),t("try_"+k)))),
    line,
    quiet?h("p",{class:"small bad"},t("try_quiet")):hot?h("p",{class:"small bad"},t("try_hot")):off?h("div",{class:"row small"},h("span",{class:"grow"},t(want>C.mic.gain?"try_low":"try_high")),h("button",{class:"btn line",onclick:()=>{set("mic.gain",want);toast(t("try_set",{x:(want>0?"+":"")+want}))}},t("try_fix"))):h("p",{class:"small good"},t("try_ok"))];
  else body=[h("div",{class:"row"},h("h2",{class:"grow"},t("try_t")),h("button",{class:"btn main",disabled:!sys().mic_id,onclick:()=>tryIt("record")},t("try_go"))),h("p",{class:"small soft"},t("try_h"))];
  trialEl.replaceChildren(...body);
}
let trialBar=null;
function unit(p,title,extra,...body){const on=get(p);return h("section",{class:"unit"+(on?"":" off")},h("div",{class:"row"},h("h2",{},title),extra,sw(p,title)),h("div",{class:"body"},body))}
function setupOf(p){
  if(p.mine)return p.mine.mic;
  const m=structuredClone(C.mic);
  for(const k of["ai","gate","nr","comp"])Object.assign(m[k],structuredClone(p[k]));
  m.eq=eqOf(p.eq);return m;
}
function applySetup(p){const was=structuredClone(C.mic),m=setupOf(p);undo(t("setup_on",{x:C.lang==="ar"?p.ar:p.en}),()=>{band=-1;set("mic",{...was,gain:C.mic.gain,mute:C.mic.mute,boost:C.mic.boost})});m.gain=C.mic.gain;m.mute=C.mic.mute;m.boost=C.mic.boost;band=-1;set("mic",m)}
const close=(a,b)=>typeof b==="number"?Math.abs(a-b)<.06:typeof b==="object"&&b?Object.keys(b).every(k=>close(a?.[k],b[k])):a===b;
function currentSetup(){
  for(const p of[...C.presets.filter(p=>p.kind==="mic").map(p=>({id:p.id,mine:p})),...S.presets.mic]){
    const w=p.mine?p.mine.mic:p;
    if(["ai","gate","nr","comp"].every(k=>close(C.mic[k],w[k]))&&(p.mine?close(C.mic.eq.bands,w.eq.bands):C.mic.eq.preset===p.eq))return p.id;
  }
}

/* ---------- equaliser ---------- */
const FREQ=[32,64,125,250,500,1000,2000,4000,8000,16000];
function eqOf(id){
  const mine=C.presets.find(p=>p.id===id);if(mine?.eq)return{...structuredClone(mine.eq),on:true,preset:id};
  const p=S.presets.eq.find(p=>p.id===id);
  const bands=p.bands?structuredClone(p.bands):FREQ.map((f,i)=>({kind:i===0?"lowshelf":i===9?"highshelf":"peak",freq:f,gain:0,q:i===0||i===9?.7:1.2,on:true}));
  return{on:true,preset:id,pre:p.pre||0,bands};
}
function mag(b,f){ // the same filter shapes the audio thread uses
  if(!b.on)return 0;
  const w=2*Math.PI*b.freq/48000,s=Math.sin(w),c=Math.cos(w),q=Math.max(.1,b.q),al=s/(2*q),A=10**(b.gain/40),k=2*Math.sqrt(A)*al;let n,d;
  switch(b.kind){
    case"lowshelf":n=[A*((A+1)-(A-1)*c+k),2*A*((A-1)-(A+1)*c),A*((A+1)-(A-1)*c-k)];d=[(A+1)+(A-1)*c+k,-2*((A-1)+(A+1)*c),(A+1)+(A-1)*c-k];break;
    case"highshelf":n=[A*((A+1)+(A-1)*c+k),-2*A*((A-1)+(A+1)*c),A*((A+1)+(A-1)*c-k)];d=[(A+1)-(A-1)*c+k,2*((A-1)-(A+1)*c),(A+1)-(A-1)*c-k];break;
    case"highpass":n=[(1+c)/2,-(1+c),(1+c)/2];d=[1+al,-2*c,1-al];break;
    case"lowpass":n=[(1-c)/2,1-c,(1-c)/2];d=[1+al,-2*c,1-al];break;
    case"notch":n=[1,-2*c,1];d=[1+al,-2*c,1-al];break;
    default:n=[1+al*A,-2*c,1-al*A];d=[1+al/A,-2*c,1-al/A];
  }
  const z=2*Math.PI*f/48000,c1=Math.cos(z),c2=Math.cos(2*z),s1=Math.sin(z),s2=Math.sin(2*z);
  const p=v=>(v[0]+v[1]*c1+v[2]*c2)**2+(v[1]*s1+v[2]*s2)**2;
  return 10*Math.log10(p(n)/p(d));
}
const X=f=>Math.log(f/20)/Math.log(1000), F=x=>20*1000**x, R=16;
function eqPanel(path,who,spec){
  const e=get(path),cv=h("canvas"),color=`var(--${who})`;
  const box=h("div",{class:"eqbox",tabindex:"0",role:"application","aria-label":t("eq")},cv);
  let bars=null,tint=null,path2=null,key="";
  const css=n=>tint[n]??=getComputedStyle(box).getPropertyValue(n).trim();
  const paint=()=>{
    tint??={};
    const r=box.getBoundingClientRect();if(!r.width)return;
    const k=devicePixelRatio||1;if(cv.width!==Math.round(r.width*k)){cv.width=Math.round(r.width*k);cv.height=Math.round(r.height*k)}
    const g=cv.getContext("2d"),W=r.width,H=r.height,y=d=>H/2-d/R*(H/2-14);g.setTransform(k,0,0,k,0,0);g.clearRect(0,0,W,H);
    const line=css("--line"),faint=css("--faint"),col=css("--"+who),ink=css("--ink");
    if(bars){g.fillStyle=ink;g.globalAlpha=.10;bars.forEach((b,i)=>{const a=X(60*(16000/60)**(i/48))*W,z=X(60*(16000/60)**((i+1)/48))*W;g.fillRect(a,H-b*H*.92,z-a-1,b*H*.92)});g.globalAlpha=1}
    g.lineWidth=1;g.font="11px 'Readex Pro',sans-serif";g.fillStyle=faint;g.strokeStyle=line;
    for(const f of[50,100,200,500,1000,2000,5000,10000]){const x=X(f)*W;g.beginPath();g.moveTo(x,0);g.lineTo(x,H);g.stroke();g.fillText(f<1000?f:f/1000+"k",x+4,H-6)}
    for(const d of[-12,-6,0,6,12]){g.globalAlpha=d?1:1;g.strokeStyle=d?line:faint;g.beginPath();g.moveTo(0,y(d));g.lineTo(W,y(d));g.stroke();g.fillText((d>0?"+":"")+d,5,y(d)-4)}
    const B=get(path).bands,on=get(path).on;g.globalAlpha=on?1:.35;
    if(B[band]){g.beginPath();for(let x=0;x<=W;x+=3){const v=y(mag(B[band],F(x/W)));x?g.lineTo(x,v):g.moveTo(x,v)}g.lineTo(W,y(0));g.lineTo(0,y(0));g.fillStyle=col;g.globalAlpha=.16;g.fill();g.globalAlpha=on?1:.35}
    // the curve only changes when a point moves; the live voice behind it must not recalculate it
    const now=W+"|"+H+JSON.stringify(B);
    if(now!==key){key=now;path2=new Path2D();for(let x=0;x<=W;x+=2){const f=F(x/W);let s=0;for(const b of B)s+=mag(b,f);const v=y(Math.max(-R,Math.min(R,s)));x?path2.lineTo(x,v):path2.moveTo(x,v)}}
    if(on){const f=g.createLinearGradient(0,0,0,H);f.addColorStop(0,col+"55");f.addColorStop(.5,col+"08");f.addColorStop(1,col+"55");const body=new Path2D(path2);body.lineTo(W,y(0));body.lineTo(0,y(0));g.fillStyle=f;g.fill(body)}
    g.strokeStyle=col;g.lineWidth=2.5;g.lineJoin="round";g.stroke(path2);
    B.forEach((b,i)=>{const px=X(b.freq)*W,py=y(cut(b)?0:b.gain);g.beginPath();g.arc(px,py,i===band?10:8,0,7);g.fillStyle=b.on?(i===band?ink:col):faint;g.fill();g.fillStyle=i===band?css("--desk"):css("--capink");g.font="600 10.5px 'Readex Pro',sans-serif";g.textAlign="center";g.fillText(i+1,px,py+4);g.textAlign="start"});
    g.globalAlpha=1;
  };
  const cut=b=>["lowpass","highpass","notch"].includes(b.kind);
  const near=(x,y0)=>{const r=box.getBoundingClientRect(),B=get(path).bands;let best=-1,bd=20;B.forEach((b,i)=>{const d=Math.hypot(X(b.freq)*r.width-(x-r.left),r.height/2-(cut(b)?0:b.gain)/R*(r.height/2-14)-(y0-r.top));if(d<bd){bd=d;best=i}});return best};
  const push=()=>{put(path+".preset","custom");wake(path+".x");throttle(path,structuredClone(get(path)));paint();info()};
  box.onpointerdown=ev=>{
    const i=near(ev.clientX,ev.clientY);band=i;paint();info();if(i<0)return;
    box.setPointerCapture(ev.pointerId);drag=true;const r=box.getBoundingClientRect();let moved=false;
    box.onpointermove=e=>{moved=true;const b=get(path).bands[i];b.freq=Math.round(Math.min(20000,Math.max(20,F((e.clientX-r.left)/r.width))));if(!cut(b)){let g=(r.height/2-(e.clientY-r.top))/(r.height/2-14)*R;b.gain=Math.abs(g)<.35?0:Math.round(Math.max(-15,Math.min(15,g))*10)/10}push()};
    box.addEventListener("lostpointercapture",()=>{box.onpointermove=null;drag=false;if(moved)set(path,structuredClone(get(path)));later=false},{once:true});
  };
  box.ondblclick=ev=>{const i=near(ev.clientX,ev.clientY);if(i>=0){get(path).bands[i].gain=0;push();draw()}};
  box.addEventListener("wheel",ev=>{const i=band>=0?band:near(ev.clientX,ev.clientY);if(i<0)return;ev.preventDefault();const b=get(path).bands[i];b.q=Math.round(Math.max(.2,Math.min(12,b.q*(ev.deltaY<0?1.12:.89)))*100)/100;push()},{passive:false});
  box.onkeydown=ev=>{const B=get(path).bands;if(ev.key==="Tab"&&!ev.shiftKey&&band<B.length-1&&band>=-1){ev.preventDefault();band++;paint();info();return}const b=B[band];if(!b)return;const d={ArrowUp:[0,.5],ArrowDown:[0,-.5],ArrowRight:[1.06,0],ArrowLeft:[1/1.06,0]}[ev.key];if(d){ev.preventDefault();if(d[0])b.freq=Math.round(Math.max(20,Math.min(20000,b.freq*d[0])));else b.gain=Math.max(-15,Math.min(15,b.gain+d[1]));push()}};
  const bandEl=h("div",{class:"band"});
  const info=()=>{
    const b=get(path).bands[band];
    if(!b){bandEl.replaceChildren(h("span",{class:"soft"},t("eq_h")));return}
    const n=(k,lo,hi,st)=>{const i=h("input",{type:"number",min:String(lo),max:String(hi),step:String(st),"aria-label":t(k==="q"?"q":k),onchange:()=>{b[k]=Math.min(hi,Math.max(lo,+i.value||0));put(path+".preset","custom");set(path,structuredClone(get(path)))}});i.value=Math.round(b[k]*100)/100;return i};
    bandEl.replaceChildren(h("strong",{},band+1),pick(b.kind,["peak","lowshelf","highshelf","highpass","lowpass","notch"].map(k=>[k,t(k)]),v=>{b.kind=v;push();draw()},t("kind")),
      h("label",{class:"row"},h("span",{class:"soft"},t("freq")),n("freq",20,20000,1),"Hz"),cut(b)?null:h("label",{class:"row"},n("gain",-15,15,.5),"dB"),h("label",{class:"row"},h("span",{class:"soft"},t("q")),n("q",.2,12,.1)),
      h("button",{class:"chip","aria-pressed":String(b.on),style:`--c:${color}`,onclick:()=>{b.on=!b.on;push()}},t("band_on")));
  };
  let seen="",at=0;if(spec)ticks.push(m=>{if(!m.s)return;const k=m.s.join();if(k===seen||performance.now()-at<75)return;seen=k;at=performance.now();bars=m.s;paint()});
  requestAnimationFrame(paint);new ResizeObserver(paint).observe(box);info();
  const opts=[...S.presets.eq.filter(p=>p.for.includes(who)).map(p=>({id:p.id,l:C.lang==="ar"?p.ar:p.en,game:who==="game"&&p.ar===p.en})),...C.presets.filter(p=>p.kind==="eq").map(p=>({id:p.id,l:p.name,mine:1}))];
  return h("section",{style:`--c:${color}`},
    h("div",{class:"row",style:"margin-bottom:12px;gap:14px"},h("h2",{class:"grow",style:"font-size:17px"},t("eq")),btn(t("save_preset"),()=>savePreset(path,who),"line"),sw(path+".on",t("eq"))),
    h("div",{class:"chips",style:"margin-bottom:14px"},opts.map((o,i)=>[o.game&&!opts[i-1]?.game?h("span",{class:"brk small soft"},t("by_game")):o.mine&&opts[i-1]&&!opts[i-1].mine?h("span",{class:"brk small soft"},t("my_presets")):null,h("button",{class:"chip","aria-pressed":String(e.preset===o.id),onclick:()=>{band=-1;set(path,eqOf(o.id))}},o.l,o.mine?h("span",{class:"x",title:t("delete"),role:"button",onclick:v=>{v.stopPropagation();dropPreset(o.id)}},"×"):null)]),
      e.preset==="custom"?h("button",{class:"chip","aria-pressed":"true"},t("custom")):null),
    box,bandEl);
}
function dropPreset(id){const was=structuredClone(C.presets),n=was.find(p=>p.id===id)?.name;set("presets",was.filter(p=>p.id!==id));undo(t("gone",{x:n}),()=>set("presets",was))}
function savePreset(path,who){
  const n=h("input",{type:"text",maxlength:"28",placeholder:t("preset_name"),"aria-label":t("preset_name"),style:"width:100%"});
  let kind=who==="mic"?"mic":"eq";
  const k=who==="mic"?h("div",{class:"seg",style:"margin-top:12px"},[["mic",t("mic")],["eq",t("eq")]].map(([v,l])=>h("button",{"aria-pressed":String(kind===v),onclick:e=>{kind=v;for(const b of k.children)b.setAttribute("aria-pressed","false");e.target.setAttribute("aria-pressed","true")}},l))):null;
  const ok=()=>{const name=n.value.trim();if(!name)return n.focus();const id="u"+Date.now();const p={id,name,kind,eq:kind==="eq"?structuredClone(get(path)):null,mic:kind==="mic"?structuredClone(C.mic):null};d.close();if(kind==="eq")put(path+".preset",id);C.presets.push(p);send({cmd:"set",path:"presets",value:C.presets});if(kind==="eq")send({cmd:"set",path:path+".preset",value:id});toast(t("preset_saved"));draw()};
  n.onkeydown=e=>{if(e.key==="Enter")ok()};
  const d=dialog(h("h1",{style:"margin-bottom:14px"},t("save_preset")),n,k,h("div",{class:"row",style:"margin-top:18px"},btn(t("save"),ok,"main"),btn(t("cancel"),()=>d.close())));n.focus();
}

/* ---------- channel effects ---------- */
function fx(){
  const i=ci(fxChan),p=`channels.${i}.fx.`,f=C.channels[i].fx,ok=canFx();
  const games=[...new Set([...L.apps.filter(a=>a.channel==="game").map(a=>a.exe),...Object.keys(C.game_presets)])];
  return h("div",{class:"page","data-keep":"fx",style:`--c:var(--${fxChan})`},
    h("div",{class:"row wrap",style:"margin-bottom:18px;gap:14px"},h("div",{class:"tabs"},IDS.map(id=>h("button",{style:`--c:var(--${id})`,"aria-pressed":String(id===fxChan),onclick:()=>{fxChan=id;band=-1;draw()}},icon(id),chName(id),C.channels[ci(id)].fx.on&&ok?h("i"):null))),h("span",{class:"grow"}),h("label",{class:"row"},h("span",{class:f.on&&ok?"":"soft"},t(f.on&&ok?"fx_on":"fx_enable")),
      h("button",{class:"sw",role:"switch","aria-checked":String(f.on&&ok),"aria-label":t("fx_enable"),disabled:!ok,onclick:()=>{set(p+"on",!f.on);if(!f.on)return;toast(t("fx_new"),6000)}}))),
    ok?null:h("div",{class:"note boxed"},h("p",{class:"grow"},t("fx_need")),btn(t("fx_need_btn"),()=>go("settings")),btn(t("fx_get"),()=>send({cmd:"open",what:"hifi"}))),
    ok&&!f.on?h("p",{class:"soft small",style:"margin-bottom:14px"},t("fx_touch")):null,
    h("div",{class:ok?"":"dim"},
      h("div",{class:"rack"+(fxChan==="chat"?"":" three")},
        unit(p+"smart.on",t("smart"),null,h("div",{style:"margin-bottom:8px"},seg(p+"smart.mode",[["quiet",t("quiet")],["balanced",t("balanced")],["loud",t("loud")]])),h("p",{class:"small soft"},t("smart_h"))),
        unit(p+"spatial.on",t("spatial"),null,slide(p+"spatial.width",t("width"),0,100,"%"),slide(p+"spatial.distance",t("distance"),0,100,"%")),
        fxChan==="chat"?unit(p+"denoise",t("denoise"),null,h("p",{class:"small soft"},t("denoise_h"))):null,
        h("section",{class:"unit"},h("div",{class:"row"},h("h2",{},t("boost"))),slide(p+"boost",t("amount"),-12,12,"dB",{step:.5}),h("p",{class:"small soft"},t("boost_h")))),
      eqPanel(p+"eq",fxChan,false),
      fxChan==="game"?h("section",{style:"margin-top:22px;max-width:640px"},h("h2",{},t("per_game")),h("p",{class:"small soft",style:"margin-bottom:6px"},t("per_game_h")),
        games.length?games.map(x=>h("div",{class:"kv"},h("div",{class:"cut"},L.apps.find(a=>a.exe===x)?.name||x),pick(C.game_presets[x]||"",[["",t("none")],...S.presets.eq.filter(e=>e.for.includes("game")).map(e=>[e.id,C.lang==="ar"?e.ar:e.en]),...C.presets.filter(p=>p.kind==="eq").map(p=>[p.id,p.name])],v=>{const k=x.replaceAll(".","%2E");if(v)C.game_presets[x]=v;else delete C.game_presets[x];send({cmd:"set",path:"game_presets."+k,value:v||null});if(v&&L.apps.some(a=>a.exe===x))set(p+"eq",eqOf(v))},x))):h("p",{class:"faint"},t("per_game_none"))):null));
}

/* ---------- sound board ---------- */
const pads=new Map();
function sounds(){
  const b=C.board,cab=!!cable()&&C.voice_on;pads.clear();
  const vol=(k,l)=>h("div",{style:"flex:1 1 190px;max-width:300px"},slide("board."+k,l,0,1,"%",{step:.01,fmt:v=>Math.round(v*100)}));
  return h("div",{class:"page","data-keep":"sounds",style:"--c:var(--board)"},
    h("div",{class:"row wrap",style:"gap:12px 26px;margin-bottom:20px"},h("button",{class:"btn main",onclick:()=>send({cmd:"sound_add"})},t("snd_add")),
      b.list.length?h("button",{class:"btn",onclick:()=>send({cmd:"sound_stop"})},t("snd_stop")):null,h("span",{class:"grow"}),vol("friends",t("snd_friends")),vol("me",t("snd_me"))),
    cab||!b.list.length?null:h("div",{class:"note boxed"},h("p",{class:"grow"},t("snd_nocable")),btn(t("how"),welcome)),
    b.list.length?h("div",{class:"pads"},b.list.map((x,i)=>pad(x,i))):h("div",{class:"blank"},icon("sounds"),h("h1",{},t("snd_none")),h("p",{class:"soft"},t("snd_none_h"))));
}
function pad(x,i){
  const fill=h("i"),e=h("div",{class:"pad",style:`--h:${(i*47)%360}`},
    h("button",{class:"hit","aria-label":x.name,onclick:()=>send({cmd:"sound_play",id:x.id}),oncontextmenu:e=>{e.preventDefault();padMenu(e,x,i)}},fill,h("strong",{class:"side"},x.name),h("span",{class:"small num"},x.key||clock2(x.secs))),
    h("button",{class:"mute","aria-label":t("more")+" "+x.name,onclick:e=>padMenu(e,x,i)},icon("dots")));
  pads.set(x.id,{e,fill,secs:x.secs});return e;
}
const clock2=s=>s<10?s.toFixed(1)+" "+t("s"):Math.round(s)+" "+t("s");
function paintPads(now){
  for(const[id,p]of pads){const on=now.includes(id);if(on===!!p.on)continue;p.on=on;p.e.classList.toggle("on",on);
    // the bar runs by itself: one instruction to the graphics card, no work while it plays
    if(!on){delete began[id];p.fill.style.transition="none";p.fill.style.transform="scaleX(0)";continue}
    began[id]??=performance.now();const gone=Math.min(p.secs,(performance.now()-began[id])/1000);
    p.fill.style.transition="none";p.fill.style.transform=`scaleX(${gone/p.secs})`;p.fill.getBoundingClientRect();
    p.fill.style.transition=`transform ${p.secs-gone}s linear`;p.fill.style.transform="scaleX(1)"}
}
const began={};
function padMenu(e,x,i){
  const p=`board.list.${i}.`,n=h("span",{class:"num small"}),v=h("input",{type:"range",min:"0",max:"1.5",step:"0.01","aria-label":t("volume"),style:"--c2:var(--board)",oninput:()=>{const k=+v.value;x.vol=k;show();throttle(p+"vol",k)}}),show=()=>{n.textContent=Math.round(x.vol*100);v.style.setProperty("--p",x.vol/1.5*100+"%")};
  v.value=x.vol;show();
  menu(e,[{l:t("rename"),f:()=>nameDialog(t("rename"),x.name,"",v=>v&&set(p+"name",v))},{l:t("snd_key")+(x.key?`: ${x.key}`:""),f:()=>keyDialog(x,p)},null,{l:t("delete"),bad:1,f:()=>ask(t("snd_del",{x:x.name}),t("yes_delete"),()=>send({cmd:"sound_delete",id:x.id}))}],x.name,
    h("div",{style:"padding:6px 11px 2px"},h("div",{class:"row"},h("strong",{class:"cut grow side"},x.name),n),v));
}
function keyDialog(x,p){
  const d=dialog(h("h1",{style:"margin-bottom:6px"},t("snd_key")),h("p",{class:"soft",style:"margin-bottom:16px"},t("key_h")),h("div",{class:"row"},keyBtn("sound:"+x.id,()=>x.key,v=>{x.key=v;put(p+"key",v);send({cmd:"set",path:p+"key",value:v})},()=>d.close()),h("span",{class:"grow"}),btn(t("close"),()=>d.close())));
  d.addEventListener("close",draw,{once:true});d.querySelector(".key").focus();
}

/* ---------- clips ---------- */
const secs=n=>n+" "+(C.lang==="ar"&&n>2&&n<11?"ثواني":t("sec"));
const span=s=>{s=Math.round(s);if(s<60)return secs(s);const m=Math.floor(s/60),r=s%60;const a=m===1?(C.lang==="ar"?t("min"):"1 "+t("min")):C.lang==="ar"&&m===2?"دقيقتين":m+" "+(C.lang==="ar"&&m>10?t("min"):t("mins"));return r?a+(C.lang==="ar"?" و":" ")+secs(r):a};
const many=n=>C.lang!=="ar"?n+(n===1?" clip":" clips"):n===1?"لقطة وحدة":n===2?"لقطتين":n+(n<11?" لقطات":" لقطة");
const clock=s=>{s=Math.max(0,s);return Math.floor(s/60)+":"+String(Math.floor(s%60)).padStart(2,"0")};
const size=b=>b>1e9?(b/1e9).toFixed(1)+" GB":Math.max(.1,b/1e6).toFixed(b<1e7?1:0)+" MB";
function screenNow(){return S.screens[C.clips.monitor]||S.screens.find(s=>s.main)||S.screens[0]||{w:1920,h:1080,hz:60}}
function mbps(){const c=C.clips;if(c.quality==="custom")return Math.min(150,Math.max(1,c.mbps));const sh=screenNow().h,hh=c.height?Math.min(c.height,sh):sh;return Math.min(150,Math.max(2,({low:6,medium:12,ultra:40}[c.quality]||22)*(hh/1080)**1.6*(c.fps/60)**.6*(c.codec==="h264"?1:.7)))}
const ENC={nvenc:"NVIDIA",amf:"AMD",qsv:"Intel"};
function clipHead(){
  const c=C.clips,st=S.clip||{},on=st.state==="on";
  const [tt,hh]=st.state==="testing"?[t("clip_test"),""]:st.recording?[t("clip_rec",{x:clock(st.rec_secs||0)}),st.game||""]:on?[t("clip_ready",{x:span(st.secs||0)}),`${st.game||""} ${st.mb?`(${st.mb} MB)`:""}`]:!c.on?[t("clip_off_t"),t("clip_off_h")]:st.state==="waiting"?[t("clip_wait_t"),t("clip_wait_h")]:[t("clip_start"),""];
  return h("div",{id:"cliphead",class:"row wrap",style:"gap:14px"},h("span",{class:"dotrec"+(st.recording?" rec":on?" on":"")}),h("div",{class:"grow"},h("h1",{},tt),hh?h("p",{class:"small soft"},hh):null),
    c.on||st.recording?[h("button",{class:"btn main",disabled:!on,onclick:()=>send({cmd:"clip_save",secs:c.secs})},t("save_last",{x:span(c.secs)})),h("button",{class:"btn",disabled:!on,onclick:()=>send({cmd:"clip_save",secs:c.secs_short})},t("save_last",{x:span(c.secs_short)}))]:btn(t("clip_on"),()=>set("clips.on",true),"main"),
    btn(st.recording?t("stop_rec"):t("record"),()=>send({cmd:"clip_record"})));
}
function clips(){
  const c=C.clips,st=S.clip||{},head=clipHead();
  const g=L.clips;
  const names=[...new Set((g?.clips||[]).map(x=>x.game).filter(Boolean))].sort();if(!names.includes(L.only))L.only="";
  const shown=(g?.clips||[]).filter(x=>!L.only||x.game===L.only);
  const body=!g?h("p",{class:"soft",style:"margin-top:24px"},t("working")):!g.clips.length?h("p",{class:"soft",style:"margin-top:26px"},t("gallery_none")):[
    h("div",{class:"row wrap",style:"margin-top:20px"},h("p",{class:"small soft grow"},many(shown.length)+(C.lang==="ar"?"، ":", "),h("span",{class:"num"},size(shown.reduce((a,x)=>a+x.size,0)))),
      names.length>1?h("div",{class:"chips",style:"--c:var(--ink)"},["",...names].map(n=>h("button",{class:"chip side","aria-pressed":String(L.only===n),onclick:()=>{L.only=n;draw()}},n||t("all_games")))):null),
    h("div",{class:"grid",style:"margin-top:12px"},shown.map(x=>h("div",{class:"clip"},h("button",{class:"pic","aria-label":t("play")+" "+x.name,style:`background-image:url("${url("thumb",x.name,x.size)}")`,onclick:()=>player(x),oncontextmenu:e=>{e.preventDefault();clipMenu(e,x)}},h("span",{class:"num"},clock(x.secs))),
      h("div",{class:"row",style:"gap:6px"},h("div",{class:"grow"},h("div",{class:"ttl cut side",title:x.name},x.game||x.name.replace(/\.mp4$/i,"")),h("div",{class:"small faint cut"},new Date(x.time).toLocaleString(C.lang==="ar"?"ar-u-nu-latn-ca-gregory":"en-GB",{day:"numeric",month:"short",hour:"numeric",minute:"2-digit"}),"  ",h("span",{class:"num"},size(x.size)))),h("button",{class:"mute","aria-label":x.name,onclick:e=>clipMenu(e,x)},icon("dots")))))) ];
  const sc=screenNow(),fps=[30,60,...(sc.hz>=118?[120]:[]),...(sc.hz>=140?[144]:[]),...(sc.hz>=236?[240]:[])];if(!fps.includes(c.fps))fps.push(c.fps);
  const f=(l,...e)=>h("div",{class:"f"},h("span",{},l),e);
  const lens=[15,30,60,120,180,300,600,1200],b=mbps(),add=(a,v)=>a.includes(v)?a:[...a,v].sort((x,y)=>x-y);
  const r=st.route;
  const side=h("aside",{"data-keep":"clipset"},h("div",{class:"row",style:"margin-bottom:16px"},h("h2",{class:"grow"},t("clip_on")),sw("clips.on",t("clip_on"))),
    h("div",{class:"fieldset"},
      f(t("when"),seg("clips.when",[["game",t("when_game")],["always",t("when_always")]])),
      f(t("length"),pick(c.secs,add(lens,c.secs).map(s=>[s,span(s)]),v=>set("clips.secs",+v),t("length"))),
      f(t("length_short"),pick(c.secs_short,add([10,15,30,60,120].filter(s=>s<=c.secs),c.secs_short).map(s=>[s,span(s)]),v=>set("clips.secs_short",+v),t("length_short"))),
      f(t("quality"),seg("clips.quality",["low","medium","high","ultra"].map(q=>[q,t(q)])),c.quality==="custom"?null:""),
      f(t("res"),pick(c.height,[[0,`${t("res_full")} (${sc.h}p)`],...[2160,1440,1080,720,480].filter(x=>x<sc.h).map(x=>[x,x+"p"])],v=>set("clips.height",+v),t("res"))),
      f(t("fps"),seg("clips.fps",fps.map(x=>[x,String(x)]))),
      c.quality==="custom"?slide("clips.mbps",t("bitrate"),2,120,"Mbps"):h("button",{class:"link small",style:"text-align:start",onclick:()=>{put("clips.mbps",Math.round(b));send({cmd:"set",path:"clips.mbps",value:Math.round(b)});set("clips.quality","custom")}},t("bitrate")+": "+t("manual")),
      h("p",{class:"small soft"},t("cost",{b:b.toFixed(0),m:Math.round((b+.2)*c.secs/8)})),
      f(t("codec"),seg("clips.codec",[["h264","H.264"],["hevc","HEVC"]]),h("p",{class:"small faint",style:"margin-top:4px"},t("codec_h"))),
      f(t("encoder"),pick(c.encoder,[["auto",t("enc_auto")],["nvenc","NVIDIA (NVENC)"],["amf","AMD (AMF)"],["qsv","Intel (Quick Sync)"],["cpu",t("enc_cpu")]],v=>set("clips.encoder",v),t("encoder")),
        h("p",{class:"small faint",style:"margin-top:5px"},r?t("works",{x:routeName(r)}):"",r?h("br"):null,h("button",{class:"link small",onclick:()=>{toast(t("working"));send({cmd:"clip_probe"})}},t("retest")))),
      S.screens.length>1?f(t("screen"),pick(c.monitor,S.screens.map((s,i)=>[i,`${i+1}: ${s.w}×${s.h} ${s.hz}Hz${s.main?" ("+t("main_s")+")":""}`]),v=>set("clips.monitor",+v),t("screen"))):null,
      h("div",{},[["clips.mic","with_mic"],["clips.separate","separate"],["clips.cursor","cursor"],["clips.sound","sound"]].map(([p,l])=>h("div",{class:"kv"},h("div",{},t(l)),sw(p,t(l))))),
      f(t("folder"),h("div",{class:"small cut num",style:"margin-bottom:8px;direction:ltr;text-align:start",title:g?.folder||S.clip_folder},g?.folder||S.clip_folder),h("div",{class:"row"},btn(t("change"),()=>send({cmd:"clip_folder_pick"})),btn(t("open_folder"),()=>send({cmd:"clip_folder_open"})))),
      f(t("keys"),["save","save_short","record"].map(k=>h("div",{class:"kv"},h("div",{class:"small"},t("k_"+k)),keyBtn(k))))));
  return h("div",{class:"clipwrap"},h("section",{"data-keep":"clips"},head,body),side);
}
function routeName(r){const e=ENC[r.enc.split("_")[1]];return e?t("works_gpu",{x:e}):t("works_cpu")}
function clipMenu(e,x){
  menu(e,[{l:t("play"),f:()=>player(x)},{l:t("share"),f:()=>send({cmd:"clip_copy",name:x.name})},{l:t("shrink",{x:C.clips.share_mb}),f:()=>{toast(t("working"),60000);send({cmd:"clip_shrink",name:x.name,mb:C.clips.share_mb})}},{l:t("rename"),f:()=>rename(x)},{l:t("reveal"),f:()=>send({cmd:"clip_reveal",name:x.name})},null,{l:t("delete"),bad:1,f:()=>ask(t("delete_q",{x:x.name}),t("yes_delete"),()=>send({cmd:"clip_delete",name:x.name}))}],x.name);
}
function rename(x){
  const n=h("input",{type:"text","aria-label":t("rename"),maxlength:"120",style:"width:100%"});n.value=x.name.replace(/\.mp4$/i,"");
  const ok=()=>{d.close();send({cmd:"clip_rename",name:x.name,to:n.value})};n.onkeydown=e=>{if(e.key==="Enter")ok()};
  const d=dialog(h("h1",{style:"margin-bottom:14px"},t("rename")),n,h("div",{class:"row",style:"margin-top:18px"},btn(t("save"),ok,"main"),btn(t("cancel"),()=>d.close())));n.select();
}
function player(x){
  const v=h("video",{src:url("clip",x.name,x.size),controls:true,autoplay:true,preload:"metadata"});
  let a=0,b=x.secs||1;const sel=h("div",{class:"sel"}),ha=h("div",{class:"hd"}),hb=h("div",{class:"hd"}),pos=h("div",{class:"pos"}),lab=h("span",{class:"num"}),bar=h("div",{class:"trimbar"},sel,ha,hb,pos);
  const D=()=>v.duration&&isFinite(v.duration)?v.duration:x.secs||1;
  const cutB=btn(t("trim"),()=>{d.close();toast(t("working"),60000);send({cmd:"clip_trim",name:x.name,from:a,to:b})},"main");
  const show=()=>{const d=D();ha.style.left=a/d*100+"%";hb.style.left=b/d*100+"%";sel.style.left=a/d*100+"%";sel.style.width=(b-a)/d*100+"%";lab.textContent=t("from_to",{a:clock(a),b:clock(b)});cutB.disabled=a<.05&&b>d-.05};
  v.onloadedmetadata=()=>{b=D();show()};v.ontimeupdate=()=>{pos.style.left=v.currentTime/D()*100+"%"};
  bar.onpointerdown=e=>{bar.setPointerCapture(e.pointerId);const r=bar.getBoundingClientRect(),at=e=>Math.min(D(),Math.max(0,(e.clientX-r.left)/r.width*D()));const p=at(e),w=Math.abs(p-a)<Math.abs(p-b)?"a":"b";
    const mv=e=>{const p=at(e);if(w==="a")a=Math.min(p,b-.5);else b=Math.max(p,a+.5);a=Math.max(0,a);v.currentTime=w==="a"?a:b;show()};mv(e);bar.onpointermove=mv;bar.onlostpointercapture=()=>{bar.onpointermove=null}};
  show();
  const bad=h("div",{class:"note boxed",hidden:true},h("p",{class:"grow"},t("no_play")),btn(t("open_out"),()=>send({cmd:"clip_open",name:x.name})));
  v.onerror=()=>{if(v.getAttribute("src")){bad.hidden=false;v.hidden=true}};
  const d=dialog(h("div",{class:"row"},h("h1",{class:"grow cut side"},x.game||x.name),btn(t("close"),()=>d.close())),v,bad,bar,
    h("div",{class:"row wrap",style:"margin-top:12px"},h("span",{class:"soft small grow"},lab),cutB,btn(t("share"),()=>send({cmd:"clip_copy",name:x.name})),h("button",{class:"btn","aria-label":t("more"),onclick:e=>clipMenu(e,x)},icon("dots"))));
  d.classList.add("wide");d.addEventListener("close",()=>{v.pause();v.removeAttribute("src");v.load()});
}

/* ---------- shortcuts ---------- */
function keyBtn(a,read=()=>C.hotkeys[a],write=v=>set("hotkeys."+a,v,false),after){
  const k=read()||"",busy=k&&S.busy_keys?.includes(a);
  const b=h("button",{class:"key"+(busy?" bad":""),title:busy?t("key_busy"):t("key_h"),"aria-label":t("k_"+a)+" "+(k||t("no_key")),onclick:()=>{
    send({cmd:"keys_pause"});b.classList.add("rec");b.textContent=t("press");
    const end=v=>{removeEventListener("keydown",kd,true);removeEventListener("pointerdown",out,true);if(v!==undefined){const twin=v&&sameKey(v,a);write(v);if(twin)toast(t("key_twin",{x:twin}),5000)}send({cmd:"keys_resume"});setTimeout(()=>{draw();after?.()},60)};
    const out=()=>end();
    const kd=e=>{e.preventDefault();e.stopPropagation();
      if(e.key==="Escape")return end();if(e.key==="Backspace"&&!e.ctrlKey&&!e.altKey)return end("");
      const n=keyName(e);if(!n)return;
      const m=[e.ctrlKey&&"Ctrl",e.altKey&&"Alt",e.shiftKey&&"Shift",e.metaKey&&"Win"].filter(Boolean);
      if(!/^(F\d+|Num.|Insert|Pause|ScrollLock|PrintScreen)$/.test(n)&&!(e.ctrlKey||e.altKey||e.metaKey)){b.textContent=t("key_bad");return}
      end([...m,n].join("+"))};
    addEventListener("keydown",kd,true);setTimeout(()=>addEventListener("pointerdown",out,true),0);
  }},k||t("no_key"));
  return b;
}
/* the same keys on two things: only one of them would ever work */
function sameKey(v,a){
  const h=Object.entries(C.hotkeys).find(([k,x])=>x===v&&k!==a);if(h)return t("k_"+h[0]);
  return C.board.list.find(x=>x.key===v&&"sound:"+x.id!==a)?.name;
}
function keyName(e){
  const c=e.code;let m;
  if((m=c.match(/^Key([A-Z])$/))||(m=c.match(/^Digit(\d)$/)))return m[1];
  if((m=c.match(/^Numpad(\d)$/)))return"Num"+m[1];
  if(/^F\d+$/.test(c))return c;
  return{ArrowUp:"Up",ArrowDown:"Down",ArrowLeft:"Left",ArrowRight:"Right",Insert:"Insert",Delete:"Delete",Home:"Home",End:"End",PageUp:"PageUp",PageDown:"PageDown",Space:"Space",Pause:"Pause",ScrollLock:"ScrollLock",PrintScreen:"PrintScreen",NumpadMultiply:"Num*",NumpadAdd:"NumPlus",NumpadSubtract:"Num-",NumpadDecimal:"Num.",NumpadDivide:"Num/",Backquote:"`",Minus:"-",Equal:"=",BracketLeft:"[",BracketRight:"]",Backslash:"\\",Semicolon:";",Quote:"'",Comma:",",Period:".",Slash:"/"}[c];
}

/* ---------- settings ---------- */
const KEYS=[["save","save_short","record","mute","share_game","share_media","monitor","show"],["game_up","game_down","chat_up","chat_down","media_up","media_down","stop_sounds"]];
function settings(){
  const s=sys(),kv=(l,e,sub)=>h("div",{class:"kv"},h("div",{},l,sub?h("div",{class:"small faint"},sub):null),e);
  const dev=(p,arr,auto,filter)=>pick(get(p),[["",auto?`${auto.name} (${t("auto_dev")})`:t("auto_dev")],...(arr||[]).filter(filter||(()=>1)).map(d=>[d.id,d.name]),...(get(p)&&!arr?.some(d=>d.id===get(p))?[[get(p),t("not_found")]]:[])],v=>set(p,v),p,!!(auto||get(p)));
  const key=k=>kv(t("k_"+k),keyBtn(k),C.hotkeys[k]&&S.busy_keys?.includes(k)?t("key_busy"):null);
  const perf=h("span",{class:"soft"});ticks.push(m=>say(perf,m.mic||m.load>.002?t("perf",{x:Math.max(.1,m.load*100).toFixed(1)})+(m.d&&cable()?t("delay",{x:m.d}):""):t("perf_idle")));
  return h("div",{class:"page","data-keep":"set"},h("div",{class:"settings"},
    h("div",{class:"stack"},h("section",{},h("h2",{},t("general")),
      kv(t("version",{x:S.version}),btn(t("up_check"),()=>{upNote=t("up_checking");upSaid();send({cmd:"update_ask"})}),upEl=h("span",{role:"status"},upNote)),
      kv(t("lang"),seg("lang",[["ar","العربية"],["en","English"]])),
      kv(t("theme"),seg("general.theme",[["auto",t("t_auto")],["dark",t("t_dark")],["light",t("t_light")]])),
      kv(t("startup"),sw("general.startup",t("startup"))),
      kv(t("hidden"),sw("general.start_hidden",t("hidden"))),
      kv(t("tray"),sw("general.close_to_tray",t("tray"))),
      kv(t("notes"),sw("general.notes",t("notes")),t("notes_h")),
      kv(t("restore"),sw("general.restore_volumes",t("restore")))),
    h("section",{},h("h2",{},t("keys")),h("p",{class:"small faint"},t("key_h")),KEYS[0].map(key),h("details",{open:L.more||KEYS[1].some(k=>C.hotkeys[k]),ontoggle:e=>{L.more=e.target.open}},h("summary",{},t("keys_more")),KEYS[1].map(key)))),
    h("div",{class:"stack"},h("section",{},h("h2",{},t("devices")),
      kv(t("d_mic"),dev("mic_device",s.mics,s.mics?.find(d=>d.default))),
      kv(t("d_hp"),dev("headphones",s.outs,s.outs?.find(d=>d.default),d=>!isCable(d.name)),t("d_hp_h")),
      kv(t("d_voice"),dev("voice_out",s.outs,s.voice_out)),
      kv(t("d_park"),dev("parking",s.outs,s.parking,d=>!d.default&&d.id!==s.voice_out?.id&&d.id!==s.headphones?.id)),
      kv(t("voice_on"),sw("voice_on",t("voice_on")))),
    h("section",{},h("h2",{},t("discord")),h("p",{class:"soft",style:"margin:8px 0 22px"},t("w3h",{x:s.friends_mic||"CABLE Output (VB-Audio Virtual Cable)"})),
      h("h2",{},t("help")),
      kv(t("reset_route"),btn(t("reset_route"),()=>send({cmd:"reset_routing"})),t("reset_route_h")),
      h("div",{class:"row wrap",style:"padding:14px 0"},btn(t("guide"),welcome),btn(t("news"),news_),btn(t("export"),()=>send({cmd:"export"})),btn(t("import"),()=>send({cmd:"import"})),btn(t("logs"),()=>send({cmd:"open",what:"log"})),btn(t("reset_all"),()=>ask(t("reset_q"),t("yes_reset"),()=>send({cmd:"reset_all"})),"warn")),
      h("p",{class:"small"},perf)))));
}

/* ---------- first run ---------- */
let wel=null;
function welcome(){
  wel?.close();
  const s=sys(),ok=!!cable();
  const st=(n,done,title,...b)=>h("div",{class:"step"+(done?" done":"")},h("div",{class:"n"},n),h("div",{},h("h2",{},title),b));
  const v=h("i");const bar=h("div",{class:"hbar",style:"margin-top:9px;--c:var(--mic)"},v);let l=0;welTick=m=>{const x=level(m.i);l=x>l?x:Math.max(x,l-.05);v.style.transform=`scaleX(${l})`};
  send({cmd:"page",name:"mic"});
  wel=dialog(h("h1",{},t("w_title")),h("p",{class:"soft"},t("w_sub")),h("div",{class:"steps"},
    st("1",false,t("w1"),h("div",{style:"margin-top:8px"},pick(C.mic_device,[["",t("dev_default")],...(s.mics||[]).filter(d=>!/cable/i.test(d.name)).map(d=>[d.id,d.name])],x=>set("mic_device",x),t("device"))),bar,h("p",{class:"small faint",style:"margin-top:6px"},t("w1h"))),
    st("2",ok,t("w2"),h("p",{class:"small soft",style:"margin:4px 0 10px"},ok?t("w2ok"):t("w2h")),ok?null:btn(t("w2btn"),()=>send({cmd:"open",what:"vbcable"}))),
    st("3",false,t("w3"),h("p",{class:"small soft",style:"margin-top:4px"},t("w3h",{x:s.friends_mic||"CABLE Output"})))),
    h("div",{class:"row"},btn(ok?t("w_go"):t("w_later"),()=>wel.close(),"main"),h("span",{class:"grow"}),seg("lang",[["ar","العربية"],["en","English"]],x=>{set("lang",x);welcome()})));
  wel.addEventListener("close",()=>{welTick=null;if(!C.welcomed)set("welcomed",true,false);send({cmd:"page",name:page})},{once:true});
}
let welTick=null;

/* ---------- update: the page waits, blurred, until the new version is in ---------- */
let upd=null,updBody=null,upNote="",upEl=null;
function upSaid(){if(upEl)upEl.textContent=upNote}
function update(u){
  if(!u||!u.state)return;
  S.update=u;upNote="";upSaid();
  if(!upd){
    wel?.close();for(const d of[...dialogs])d.close();document.querySelector(".menu")?.remove();
    updBody=h("div");upd=h("dialog",{class:"upd","aria-label":t("up_title")},updBody);
    upd.addEventListener("cancel",e=>e.preventDefault());upd.addEventListener("keydown",e=>{if(e.key==="Escape")e.preventDefault()});
    root_.classList.add("wait");app.append(upd);upd.showModal();
  }
  const go_=()=>{send({cmd:"update"});update({...u,state:"downloading",pct:0})},v=t("up_ver",{x:u.version,s:size(u.size||0)});
  const busy=u.state==="downloading"||u.state==="installing",pct=u.state==="installing"?100:u.pct||0;
  if(busy&&updBody.dataset.s==="busy"){updBody.querySelector(".hbar i").style.transform=`scaleX(${pct/100})`;updBody.querySelector(".st").textContent=u.state==="installing"?t("up_install"):t("up_down",{x:pct});return}
  updBody.dataset.s=busy?"busy":u.state;
  updBody.replaceChildren(...(busy?[h("h1",{},t("up_busy")),h("p",{class:"soft st"},u.state==="installing"?t("up_install"):t("up_down",{x:pct})),h("div",{class:"hbar"},h("i",{style:`transform:scaleX(${pct/100})`}))]
    :u.state==="failed"?[h("h1",{},t("up_fail")),h("p",{class:"soft"},t(u.why==="checksum"?"up_sum":u.why==="install"?"up_inst":"up_net")),h("div",{class:"row wrap"},btn(t("up_again"),go_,"main"),btn(t("up_page"),()=>send({cmd:"open",what:"releases"})),btn(t("up_skip"),closeUpdate,"line"))]
    :[h("h1",{},t("up_title")),h("p",{class:"soft"},v),h("p",{class:"small faint"},t("up_h")),btn(t("up_now"),go_,"main big")]));
  updBody.querySelector("button")?.focus({focusVisible:false});
}
function closeUpdate(){upd?.remove();upd=null;root_.classList.remove("wait");S.update=null}

/* ---------- dialogs, menus, toasts ---------- */
const dialogs=[];
function dialog(...kids){
  const d=h("dialog",{onclick:e=>{if(e.target===d){const r=d.getBoundingClientRect();if(e.clientX<r.left||e.clientX>r.right||e.clientY<r.top||e.clientY>r.bottom)d.close()}}},kids);
  dialogs.push(d);app.append(d);d.showModal();
  d.addEventListener("close",()=>{dialogs.splice(dialogs.indexOf(d),1);d.remove()});
  return d;
}
function ask(q,yes,f){const d=dialog(h("p",{style:"font-size:15.5px;margin-bottom:20px"},q),h("div",{class:"row"},btn(yes,()=>{d.close();f()},"main"),btn(t("cancel"),()=>d.close())))}
function menu(e,items,label,top){
  document.querySelector(".menu")?.remove();
  const m=h("div",{class:"menu",role:"menu","aria-label":label},top,top?h("hr"):null,items.map(i=>i?.h?h("div",{class:"small faint",style:"padding:3px 11px 4px"},i.h):i?h("button",{role:"menuitem",style:`${i.c?"--c:"+i.c+";":""}${i.bad?"color:var(--bad)":""}`,onclick:()=>{end();i.f()}},i.c?h("i"):null,h("span",{class:"grow cut side"},i.l),i.on?"✓":null):h("hr")));
  const host=dialogs.at(-1)||app;host.append(m);
  const r=e.currentTarget?.getBoundingClientRect?.()||e.target.getBoundingClientRect(),w=m.offsetWidth,hh=m.offsetHeight;
  let x=e.clientX||r.left+10,y=e.clientY||r.bottom;if(document.dir==="rtl")x-=w;
  m.style.left=Math.max(8,Math.min(innerWidth-w-8,x))+"px";m.style.top=Math.max(8,Math.min(innerHeight-hh-8,y+4))+"px";
  const end=()=>{m.remove();removeEventListener("pointerdown",o,true);removeEventListener("keydown",k,true)};
  const o=e=>{if(!m.contains(e.target))end()},k=e=>{const b=[...m.querySelectorAll("button")],i=b.indexOf(document.activeElement);if(e.key==="Escape"){e.preventDefault();e.stopPropagation();end()}else if(e.key==="ArrowDown"){e.preventDefault();b[(i+1)%b.length].focus()}else if(e.key==="ArrowUp"){e.preventDefault();b[(i-1+b.length)%b.length].focus()}};
  setTimeout(()=>{addEventListener("pointerdown",o,true);addEventListener("keydown",k,true)},0);m.querySelector("button").focus({focusVisible:false});
}
const toastEl=h("div",{id:"toast",role:"status"});let toT;
/* say what happened, and offer the way back */
function undo(s,f){toast(s,7000,f)}
function toast(s,ms=3200,back){toastEl.replaceChildren(s,back?h("button",{class:"link",onclick:()=>{toastEl.classList.remove("on");back()}},t("undo")):"");toastEl.classList.toggle("can",!!back);(dialogs.at(-1)||app).append(toastEl);requestAnimationFrame(()=>toastEl.classList.add("on"));clearTimeout(toT);toT=setTimeout(()=>toastEl.classList.remove("on"),ms)}

/* ---------- messages from the program ---------- */
/* the volume keys of the keyboard move the master fader; nothing else on a page needs to know */
const onlyMaster=(a,b)=>JSON.stringify({...a,master:0,master_mute:0})===JSON.stringify({...b,master:0,master_mute:0});
/* what this version brought, once after an update and any time from the settings */
function news_(){
  const l=NEWS[C.lang]||NEWS.ar,d=dialog(h("h1",{},t("news_t",{x:S.version})),h("ul",{class:"news"},l.map(([a,b])=>h("li",{},h("strong",{},a),h("span",{class:"soft"},b)))),btn(t("news_ok"),()=>d.close(),"main"));
}
window.W={on(m){
  if(!S&&m.ev!=="hello")return;
  switch(m.ev){
    case"m":L.meters=m;paintMeters();if(pads.size)paintPads(m.pl||[]);if(trialBar)trialBar.style.transform=`scaleX(${m.ta||0})`;welTick&&welTick(m);break;
    case"hello":S=m;C=m.config;L.apps=m.apps||[];draw();if(m.update?.state)update(m.update.state==="failed"?{...m.update,state:"available"}:m.update);else if(!C.welcomed){set("general.seen",m.version,false);welcome()}else if(C.general.seen!==m.version){set("general.seen",m.version,false);news_()}break;
    case"update":update(m);break;
    case"update_checked":upNote=t(m.ok?"up_none":"up_off");upSaid();break;
    case"config":C=m.config;draw();break;
    case"system":{const had=!!cable(),quick=onlyMaster(S.system,m);S.system=m;if(quick&&page!=="mixer")break;news();if(!had&&cable()&&wel?.open)welcome();break}
    case"apps":L.apps=m.apps;if(page==="mixer"||page==="fx")news();break;
    case"trial":L.trial=m;paintTrial();break;
    case"clip_state":{const o=JSON.stringify(S.clip?.route||null);if(m.state==="testing")m.route=S.clip?.route;S.clip=m;if(page==="clips"){if(JSON.stringify(m.route||null)!==o)draw();else{const e=document.getElementById("cliphead");if(e&&!drag)e.replaceWith(clipHead())}}break}
    case"clips":L.clips=m;S.clip_folder=m.folder;if(page==="clips")news();break;
    case"keys":S.busy_keys=m.busy;if(page==="settings"||page==="clips"||page==="sounds")news();break;
    case"clip_saved":toast(t(m.how,{x:m.name,s:size(m.size)}),5000);break;
    case"clip_error":toast(t("e_"+m.what),7000);break;
    case"clip_probe":toast(m.ok?t("works",{x:routeName(m.route)}):t("probe_bad",{x:String(m.route).split("\n").at(-1).slice(0,140)}),7000);if(m.ok){S.clip={...S.clip,route:m.route}}draw();break;
    case"game_preset":toast(t("game_preset"));break;
    case"toast":toast(t(m.text));break;
  }
}};
matchMedia("(prefers-color-scheme: dark)").addEventListener("change",draw);
addEventListener("contextmenu",e=>{if(!e.target.closest("input,.num"))e.preventDefault()});
addEventListener("keydown",e=>{if((e.ctrlKey&&/^[rpfgu]$/i.test(e.key))||e.key==="F5"||e.key==="F3"||e.key==="F7")e.preventDefault()});
addEventListener("dragover",e=>e.preventDefault());addEventListener("drop",e=>e.preventDefault());
if(native)send({cmd:"hello"});
else{const es=new EventSource("/events?k="+key);es.onopen=()=>send({cmd:"hello"});es.onmessage=e=>W.on(JSON.parse(e.data))}
