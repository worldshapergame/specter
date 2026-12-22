// Sample the measured propagation paths on the visible surface at every
// output pixel. The same draw projects the field's energy flux onto it.
[[vk::binding(0)]] StructuredBuffer<float4> field;
[[vk::binding(1)]] Texture2D<float> depth;

// The same optical mapping and depth conventions as the displayed image.
// Wide views store inverse radial depth. The ordinary lens stores inverse Z.
float3 direction(float2 p, uint lens) {
    float3 f=field[2].xyz,r=field[3].xyz,d=-field[4].xyz;
    if(lens==0) return f+r*p.x+d*p.y;
    if(lens==4) return normalize(f*(1-0.25*dot(p,p))+r*p.x+d*p.y);
    if(lens==3) return normalize(f*cos(p.x)+r*sin(p.x)+d*p.y);
    float q=0.25*p.x*p.x;
    float3 h=f*(1-q)+r*p.x;
    if(lens==2) return normalize(h+d*p.y);
    float v=p.y/(1+0.35*q);
    return normalize(h*(max(1-0.25*v*v,0.001)/(1+q))+d*v);
}
float2 project(float3 v,uint lens,uint basis) {
    float x=dot(v,field[basis+1].xyz),y=-dot(v,field[basis+2].xyz),z=dot(v,field[basis].xyz);
    if(lens==0) return float2(x,y)/max(z,0.0001);
    float h=max(length(float2(x,z)),1e-6);
    if(lens==4) return 2*float2(x,y)/max(length(v)+z,0.0001);
    if(lens==3) return float2(atan2(x,z),y/h);
    float u=2*x/max(h+z,0.0001);
    return float2(u,lens==2 ? 2*y/max(h+z,0.0001) : 2*y*(1+0.0875*u*u)/(length(v)+h));
}

float nearness(float2 uv) {
    float2 size=field[0].zw;
    float2 p=uv*size-0.5;
    int2 base=int2(floor(p));
    int2 last=int2(size)-1;
    float a=depth.Load(int3(clamp(base,0,last),0));
    float b=depth.Load(int3(clamp(base+int2(1,0),0,last),0));
    float c=depth.Load(int3(clamp(base+int2(0,1),0,last),0));
    float d=depth.Load(int3(clamp(base+int2(1,1),0,last),0));
    float2 f=frac(p);
    // Interpolate Fast depth only inside the same continuous surface.
    float hi=max(max(a,b),max(c,d)),lo=min(min(a,b),min(c,d));
    if(lo<0.92*hi) f=step(0.5,f);
    return lerp(lerp(a,b,f.x),lerp(c,d,f.x),f.y);
}


float4 sampleGrid(float3 at,uint i,uint lane) {
    float4 cell=field[14+i];
    float3 u=(at-cell.xyz)/cell.w;
    uint n=uint(field[8].x);
    uint3 size=uint3(n,n,uint(field[8].y));
    if(any(u<0)||any(u>float3(size-1)))return 0;
    uint3 p=min(uint3(u),size-2);
    float3 w=u-float3(p);
    uint index=uint(field[9].y)+lane*uint(field[8].w)+i*uint(field[8].z)+p.x+n*(p.y+n*p.z);
    uint upper=index+n*n;
    float4 a=lerp(field[index],field[index+1],w.x);
    float4 b=lerp(field[index+n],field[index+n+1],w.x);
    float4 c=lerp(field[upper],field[upper+1],w.x);
    float4 d=lerp(field[upper+n],field[upper+n+1],w.x);
    return lerp(lerp(a,b,w.y),lerp(c,d,w.y),w.z);
}
float4 pressureSquared(float3 at,uint lane) {
    float3 edges=field[8].xxy-1;
    uint count=uint(field[9].x);
    uint best=count-1;
    uint second=best;
    float fine=1e30,coarse=1e30,blend=0;
    for(uint i=0;i<count;++i){
        float4 cell=field[14+i];
        float3 u=(at-cell.xyz)/cell.w;
        float3 margins=min(u,edges-u);
        float dist=min(margins.x,min(margins.y,margins.z));
        if(dist<0)continue;
        if(cell.w<fine || (cell.w==fine && dist>blend)){
            second=best;coarse=fine;
            best=i;fine=cell.w;blend=saturate(dist);
        }else if(cell.w<coarse){
            second=i;coarse=cell.w;
        }
    }
    float4 value=sampleGrid(at,best,lane);
    if(blend<1 && best!=second)value=lerp(sampleGrid(at,second,lane),value,blend);
    return value;
}
// The wave and its direction are evaluated at the same visible surface.
// A mark has a location and size in metres. Only its antialiasing uses pixels.
[shader("vertex")]
float4 surface(uint i: SV_VertexID) : SV_Position {
    return float4(i==1 ? 3 : -1,i==2 ? 3 : -1,0,1);
}

// Use the dominant plane only to locate centres. Lift the offset back onto
// the actual tangent plane so foreshortening and tilt come from the surface.
// Successive diagonals alternate direct and returning energy.
float surfaceMark(float3 at, float3 view, float3 n, float3 dx, float3 dy, float spacing) {
    float3 a=abs(n);
    float3 axis=a.z>=max(a.x,a.y) ? float3(0,0,1) :
                a.x>=a.y ? float3(1,0,0) : float3(0,1,0);
    float3 e=axis.zxy, f=axis.yzx;
    float2 st=float2(dot(at,e),dot(at,f))/spacing;
    float2 diag=float2(st.x+st.y,st.x-st.y);
    float2 cell=floor(diag+0.5);
    float2 local=diag-cell;
    float3 p=0.5*(e*(local.x+local.y)+f*(local.x-local.y));
    p-=axis*(dot(p,n)/dot(axis,n));
    if(dot(p,p)>0.105)return 0;
    uint family=uint(int(cell.x+cell.y)&1);
    float3 centre=at-spacing*p;
    float4 flux=pressureSquared(centre,4+family);
    if(flux.w<=0)return 0;

    // Normalise after dividing by power to preserve even very quiet tails.
    float3 mean=flux.xyz/flux.w;
    float coherence=length(mean);
    float3 travel=mean/max(coherence,1e-20);
    float energy=sqrt(sqrt(flux.w))*sqrt(sqrt(saturate(coherence)));
    float size=sqrt(energy/(energy+0.055));
    float outward=dot(travel,n);
    float3 tangent=travel-n*outward;
    float along=saturate(length(tangent));
    float3 dir=tangent/max(along,1e-8);
    float3 side=cross(n,dir);
    float axial=dot(travel,view);
    // End-on arrivals and normal incidence both need a readable footprint.
    float transverse=min(along,sqrt(saturate(1-axial*axial)));
    float endOn=1-smoothstep(0.18,0.50,transverse);
    float halfSpan=0.071+0.201*size*sqrt(along);
    float x=dot(p,dir), y=abs(dot(p,side));
    float u=saturate(0.5+0.5*x/halfSpan);
    float head=smoothstep(0.64,0.72,u)*saturate((1-u)*3.58);
    float width=(0.005+0.012*u+0.036*head)*(0.72+0.28*size);
    float2 foot=float2(length(float2(dot(dx,dir),dot(dy,dir))),
                       length(float2(dot(dx,side),dot(dy,side))))/spacing;
    foot=clamp(foot,0.0005,0.09);
    float stroke=saturate(0.5+(halfSpan-abs(x))/foot.x)
                *saturate(0.5+(max(width,0.36*foot.y)-y)/foot.y);
    float ink=stroke*(0.14+0.86*smoothstep(0,0.72,u));
    if(endOn>0 || coherence==0) {
        float r=length(p);
        float3 radial=p/max(r,1e-8);
        float edge=clamp(length(float2(dot(dx,radial),dot(dy,radial)))/spacing,0.0005,0.09);
        bool incoming=abs(axial)>abs(outward) ? axial<0 : outward>0;
        float radius=(0.048+0.095*size*max(abs(axial),abs(outward)))*(incoming ? 1.0 : 0.74);
        float ring=saturate(0.5+(max(0.013,0.39*edge)-abs(r-radius))/edge);
        float spot=saturate(0.5+(0.027+0.033*size-r)/edge);
        ink=coherence==0 ? spot : lerp(ink,incoming ? max(spot,0.77*ring) : ring,endOn);
    }
    if(ink<=0)return 0;
    // Do not continue a shape across a silhouette or around a corner.
    float3 ray=centre-field[1].xyz;
    uint lens=uint(field[2].w);
    float2 q=project(ray,lens,5)/float2(field[3].w,field[4].w)*0.5+0.5;
    if(all(q>=0)&&all(q<1)){
        float inv=nearness(q);
        float expected=lens==0 ? dot(ray,field[5].xyz) : length(ray);
        if(inv<=0 || abs(inv*expected-field[1].w)>0.028*field[1].w)return 0;
    }
    return ink*max(0.065,0.91*size);
}

float surfaceInk(float3 v, float3 dx, float3 dy, float2 scale) {
    float3 face=cross(dx,dy);
    float area=length(face);
    if(area<=1e-12)return 0;
    float3 n=face/area;
    float3 view=normalize(v);
    if(dot(n,view)>0)n=-n;
    float3 at=field[1].xyz+v;
    // Cross-fade between fixed half-metre, metre, two-metre ... grids.
    // Rotating the camera cannot drag their anchors along the wall.
    float mpp=2*length(v)*scale.x*field[0].x;
    float lod=clamp(log2(max(1.,mpp*96.)),0.,6.);
    float spacing=0.5*exp2(floor(lod));
    float blend=smoothstep(0.65,1.,frac(lod));
    float ink=surfaceMark(at,view,n,dx,dy,spacing);
    if(blend>0)ink=lerp(ink,surfaceMark(at,view,n,dx,dy,spacing*2),blend);
    return ink;
}

[shader("fragment")]
float4 light(float4 position: SV_Position) : SV_Target {
    float2 uv=position.xy*field[0].xy;
    uint lens=uint(field[2].w);
    float2 scale=float2(field[3].w,field[4].w);
    float3 way=direction((2*uv-1)*scale,lens);
    // Reproject into the frame that owns this depth when the late warp
    // turns the camera. Don't paint newly exposed pixels with edge depth.
    float2 q=project(way,lens,5)/scale*0.5+0.5;
    float near=nearness(saturate(q));

    // Sample the air column as well as the visible surface. An open pixel
    // has no artificial terminating surface, only the local volume integral.
    float3 from=field[1].xyz;
    float d=near>0 ? field[1].w/near : 0;
    if(lens==0) d/=max(dot(way,field[5].xyz),0.0001);
    float3 v=way*d;
    float3 dx=ddx(v),dy=ddy(v);
    if(any(q<0)||any(q>1))return 0;
    float3 column=near>0 ? v : normalize(way)*field[12+uint(field[9].x)].w*(field[8].x-1)*0.5;
    // Interpolate hue times power before dividing. Each 2x2 footprint
    // samples all four equal-energy quantiles of the measured spectrum.
    uint lane=(uint(position.x)&1)+2*(uint(position.y)&1);
    float4 power=(pressureSquared(from+column*0.25,lane)+pressureSquared(from+column*0.75,lane))*0.5;
    float4 wall=0;
    if(near>0){
        wall=pressureSquared(from+v,lane);
        power=lerp(power,wall,0.65);
    }
    // A ray starts at the exact receiver. Integrate the near segment
    // using the measured ear, even for an unobstructed ray into the sky.
    float earWeight=min(0.25,field[14].w/max(length(column),field[14].w));
    power=lerp(power,field[10+lane],earWeight);
    if(power.w<=0)return 0;
    float3 hue=power.xyz/power.w;
    float level=sqrt(sqrt(power.w));
    float opacity=0.65*level/(level+0.115);
    if(field[9].z>0 && near>0 && wall.w>0){
        float ink=surfaceInk(v,dx,dy,scale);
        float3 colour=lerp(wall.xyz/wall.w,1.,0.52);
        float under=opacity*(1-ink);
        return float4((hue*under+colour*ink)/(under+ink),under+ink);
    }
    return float4(hue,opacity);
}
