// Coordinates use logical, top-down window pixels. Derived from the 3.x
// fabric and ribbon shaders. Both panes, their highlights and the navigation
// lens share one frame of uniforms. No readback of previous frames.
struct Scene {
    viewport: vec4f, // width, height, time, physical pixels per logical point
    pointer: vec4f,  // position, presence, frost
    rail: vec4f,     // midpoint, half extent
    dock: vec4f,
    tab: vec4f,
    search: vec4f,
    menu: vec4f,
    tone: vec4f,     // transparency, brightness, grain, shimmer
    wave: vec4f,     // phase, bass, visibility, radius
}
@group(0) @binding(0) var<uniform> s: Scene;

struct Point {
    @builtin(position) pos: vec4f,
    @location(0) uv: vec2f,
};
@vertex fn vertex(@builtin(vertex_index) n: u32) -> Point {
    let v = vec2f(f32((n << 1u) & 2u), f32(n & 2u));
    return Point(vec4f(2.0*v - 1.0,0.0,1.0), vec2f(v.x,1.0-v.y));
}
fn rounded(q: vec2f, radius: f32)->f32{
    return length(max(q,vec2f(0.0))) + min(max(q.x,q.y),0.0) - radius;
}
fn pixel_coverage(d: f32) -> f32 {
    return clamp(0.5 - d * s.viewport.w, 0.0, 1.0);
}
fn lens(pixel: vec2f, box: vec4f, requested_radius: f32, reach: f32) -> vec4f {
    if box.z <= 0.0 || box.w <= 0.0 {return vec4f(0.0);}
    let radius = min(requested_radius, min(box.z, box.w));
    let p = pixel - box.xy;
    let gap = abs(p) - box.zw;
    let nearest = max(gap.x,gap.y);
    // Only the curved rim bends the fabric. Respect the half physical
    // pixel of antialiasing on either side at every DPI.
    let aa = 0.5 / s.viewport.w;
    if nearest >= aa { return vec4f(0.0); }
    if nearest < -max(max(radius,reach),aa) { return vec4f(0.0,0.0,0.0,1.0); }
    let q = gap + radius;
    let corner = max(q,vec2f(0.0));
    let distance = length(corner);
    let d = distance + min(max(q.x,q.y),0.0) - radius;
    let inside = pixel_coverage(d);
    if d >= 0.0 || d < -reach {return vec4f(0.0,0.0,0.0,inside);}
    let normal = sign(p) * select(select(vec2f(0.0,1.0), vec2f(1.0,0.0), q.x>q.y), corner/max(distance,0.001), distance>0.001);
    let edge = smoothstep(-reach,0.0,d);
    let light = dot(normal,normalize(vec2f(-0.52,-0.88)));
    let reflection = (light*light)*(light*light);
    let glint = (0.16+0.58*reflection)*smoothstep(-5.0,0.0,d) + 0.10*edge*reflection;
    return vec4f(vec3f(normal*edge*reach*1.5,glint)*smoothstep(0.0,3.4,-d),inside);
}
fn band(d:f32, width:f32,spread:f32)->f32{
    let soft=sqrt(width*width+spread*spread);
    return width/soft*(1.0-smoothstep(0.0,soft,d));
}
fn noise(point:vec2f)->f32{
    return fract(52.982 * fract(dot(point,vec2f(0.06711,0.005837)))) - 0.5;
}
@fragment fn fabric(in:Point)->@location(0) vec4f{
    let size=s.viewport.xy;
    let pixel=in.uv*size;
    let side=lens(pixel,s.rail,22.0,24.0);
    let dock=lens(pixel,s.dock,25.0,20.0);
    let tab=lens(pixel,s.tab,s.tab.w,12.0);
    let find=lens(pixel,s.search,17.0,10.0);
    let menu=lens(pixel,s.menu,min(20.0,s.menu.w),14.0);
    let bend=menu.xyz*vec3f(1.35,1.35,0.70)+side.xyz+dock.xyz+tab.xyz*vec3f(1.2,1.2,0.68)+find.xyz*vec3f(0.9,0.9,0.48);
    let uv=(in.uv-bend.xy/size)*vec2f(1.0,-1.0)+vec2f(0.0,1.0);
    let aspect=vec2f(size.x/size.y,1.0);
    let delta=(uv-vec2f(s.pointer.x,1.0-s.pointer.y))*aspect;
    var proximity=s.pointer.z*exp(-4.5*dot(delta,delta));
    if s.rail.z>0.0{
        let gap=abs(pixel-s.rail.xy)-s.rail.zw;
        proximity*=mix(0.18,1.0,smoothstep(0.0,80.0,max(gap.x,gap.y)));
    }
    let p=(uv-0.5)*aspect-proximity*(0.19*delta+vec2f(0.09,-0.058));
    let t=s.viewport.z*0.24;
    var q=p/aspect;
    q.x+=0.065*sin(4.2*q.y+t)+0.036*cos(5.0*q.x-0.73*t);
    q.y+=0.10*sin(q.x*5.2+0.76*t)-0.055*cos(q.y*4.0-t);
    let sweep=q.y-0.54*q.x+0.14*sin(4.6*q.x-0.53*t);
    let l=vec2f((q.x+0.34-0.11*sin(0.91*t))*1.62,(sweep-0.29)*3.32);
    let r=vec2f((q.x-0.4+0.12*cos(0.63*t))*1.86,(sweep+0.32)*2.92);
    let key=1.0-smoothstep(0.0,1.0,length(l));
    let fill=1.0-smoothstep(0.0,1.0,length(r));
    var silver=0.57*key*key+0.48*fill*fill+0.14*(key+fill);
    silver+=0.16*proximity*(key+fill);
    let fold=sweep+0.086*cos(5.0*q.x+0.46*t);
    let crest=abs(fold-0.107);
    let echo=abs(fold+0.175);
    let spread=max(side.w, menu.w)*2.74*s.pointer.w/size.y;
    silver+=0.17*band(crest,0.068,spread)+0.13*band(crest,0.016,spread)+0.15*band(echo,0.05,spread);
    silver+=bend.z*mix(1.0,0.16,side.w)*(s.tone.w+0.5);
    silver*=mix(1.0,0.52,side.w);
    silver+=tab.w*0.04+find.w*0.018;
    let transparency=mix(1.0,s.tone.x,clamp(side.w+dock.w,0.0,1.0));
    let grain=noise(in.pos.xy)*(smoothstep(0.0,0.012,silver)/255.0+0.08*s.tone.z);
    let luma=clamp(silver*0.63*transparency*s.tone.y+grain+0.02*s.tone.y,0.0,1.0);
    return vec4f(vec3f(luma),1.0);
}

fn hero_mask(uv:vec2f)->f32{
    let edge=abs((uv-0.5)*s.viewport.xy)-s.viewport.xy*0.5+s.wave.w;
    return pixel_coverage(rounded(edge,s.wave.w));
}
@fragment fn eclipse(in:Point)->@location(0) vec4f{
    let uv=in.uv;
    let grad=uv.x*0.90+uv.y*0.10;
    var bg=mix(0.082,0.035,smoothstep(0.0,0.43,grad));
    bg+=0.13*(smoothstep(0.43,0.72,grad)-smoothstep(0.72,1.0,grad));
    bg+=0.18*max(0.0,1.0-length((uv-vec2f(0.68,0.52))/vec2f(0.46,0.75)));
    bg+=0.27*max(0.0,1.0-length((uv-vec2f(0.90,1.15))/vec2f(0.59,1.07)));
    let dust=noise(floor(in.pos.xy*0.66));
    bg+=0.42*smoothstep(0.4988,0.5,dust)*smoothstep(0.17,0.56,uv.x);
    let w=s.viewport.x/s.viewport.y;
    let z=(uv-vec2f(0.71,0.48))*vec2f(w,1.0)/0.37;
    let edge=length(z)-1.0;
    let key=clamp(dot(z,vec2f(-0.54,-0.76))+0.13,0.0,1.0);
    let rim=exp(-abs(edge)*7.0);
    let glow=exp(-length(z+vec2f(0.52,0.85))*1.1);
    let back=bg+0.20*rim*key+0.27*glow+0.13*key*exp(-abs(edge)*1.6);
    let shade=smoothstep(0.17,1.33,length(z-vec2f(0.28,0.32)));
    var disc=mix(bg,0.05,shade)+0.26*rim*key+0.12*glow;
    disc+=key*0.59*exp(-abs(edge)*13.0)+0.16*exp(-abs(edge)*32.0);
    var c=mix(disc,back,smoothstep(-0.006,0.006,edge));
    c+=0.10*exp(-abs(edge)*79.0)+noise(in.pos.xy)*0.012;
    let a=s.wave.z*hero_mask(uv);
    return vec4f(vec3f(c*a),a);
}

struct Strand {
    @builtin(position) pos: vec4f,
    @location(0) dye: vec4f,
    @location(1) uv: vec2f,
    @location(2) fade: f32,
};
@vertex fn ribbon(@builtin(vertex_index) n:u32)->Strand{
    let i=clamp(i32(n%262u)-2,0,257);
    let v=f32(n/262u)/111.0;
    let u=f32(i/2)/128.0;
    let edge=f32(i%2)-0.5;
    let phase=s.wave.x;
    let x=u+0.045*cos(v*4.0+u*7.0+phase)*sin(u*3.141593);
    let env=pow(sin(u*2.89),1.25);
    let strand=0.285*sin(10.3*u-3.1*v+phase+0.3)+0.135*cos(16.0*u+1.6*v+phase)+0.29*(v-0.5);
    let offset=env*strand*(0.92+0.19*s.wave.y)+0.072*sin(7.0*u+4.0*v);
    let y=0.50+offset/(1.0+0.82*offset*offset);
    let glint=pow(0.5+0.5*cos(u*30.0-2.8*v-0.48*phase+2.0),3.0);
    let light=0.49+0.47*glint+0.12*sin(17.0*u+phase);
    let alpha=(0.27+0.54*pow(abs(sin(9.3*v+0.6)),4.0))*smoothstep(0.0,0.24,u)*smoothstep(0.05,0.45,u);
    let uv=vec2f(0.20+x*0.80,0.17+0.96*y);
    let h=max(5.2/s.viewport.y,0.008);
    return Strand(vec4f(2.0*uv.x-1.0,1.0-2.0*uv.y+edge*h,0.0,1.0),vec4f(vec3f(light)*alpha,alpha),uv,2.0*edge);
}
@fragment fn thread_color(in:Strand)->@location(0) vec4f{
    let coverage=1.0-smoothstep(0.10,1.0,abs(in.fade));
    return in.dye*hero_mask(in.uv)*coverage*0.67*s.wave.z;
}
