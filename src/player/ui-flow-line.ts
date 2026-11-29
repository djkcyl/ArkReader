// Torappu/UI/FlowLine: the GLES3 program's UV distortion, masking and tint.
export const flowLineFragment = `#version 300 es
precision highp float;
in vec2 uv;in vec4 vertexColor;out vec4 result;
uniform sampler2D _BaseTex,_MaskTex;
uniform vec4 _Color,_BaseTex_ST,_MaskTex_ST;
uniform vec2 _UVSpeed,_MaskTexSpeed;
uniform float time,_RGBControl,_ColorIntensity,_Distortion,_DistortionFrequency,_DistortionSpeed,_DistortionIntensity,_DistortionReverseIntensity,_DistortionRandomSpeed,_DistortionIntensityFrequency,_DistortionOffset,_DistortionRandomIntensity,_Mask,_MaskThreshold,_MaskSmoothness,_MaskEdgeMin,_MasKEdgeOffset,_MaskEdgeSmoothness;
void main(){
 vec3 random=vertexColor.rgb*2.-1.;
 vec2 speed=_RGBControl>0.?random.x*_UVSpeed:_UVSpeed;
 float randomSpeed=_RGBControl>0.?random.y*_DistortionRandomSpeed:_DistortionRandomSpeed;
 float offset=_RGBControl>0.?random.z+_DistortionOffset:_DistortionOffset;
 vec2 base=uv*_BaseTex_ST.xy+_BaseTex_ST.zw;
 vec2 at=base+time*speed;
 float randomTime=time*randomSpeed;
 float amplitude=1.+_DistortionRandomIntensity*(sin(sin(at.x*_DistortionIntensityFrequency+randomTime)+sin(randomSpeed*at.x*_DistortionIntensityFrequency+sin(randomTime)*.5))-1.);
 float phase=at.x*_DistortionFrequency+offset;
 float y=(sin(phase+_DistortionSpeed*time)*_DistortionIntensity+sin(phase-_DistortionSpeed*time)*_DistortionReverseIntensity)*amplitude+at.y;
 if(_Distortion>0.)at.y=clamp(y,0.,1.);
 vec4 color=texture(_BaseTex,at)*_Color*_ColorIntensity;
 color.a*=vertexColor.a;
 if(_Mask>0.){
  float mask=texture(_MaskTex,at*_MaskTex_ST.xy+_MaskTex_ST.zw+time*_MaskTexSpeed).r;
  float t=clamp((mask-_MaskThreshold)/_MaskSmoothness,0.,1.);
  float edge=clamp((abs(base.x-.5-_MasKEdgeOffset)-_MaskEdgeMin)/_MaskEdgeSmoothness,0.,1.);
  color.a*=t*t*(3.-2.*t)*(1.-edge*edge*(3.-2.*edge));
 }
 result=color;
}`;
// Same shader for authored Image quads and UIParticle meshes.
const flowConstants: Record<string, string> = {
  _Color: 'cb[0]',
  _BaseTex_ST: 'cb[1]',
  _MaskTex_ST: 'cb[2]',
  _UVSpeed: 'cb[3].xy',
  _MaskTexSpeed: 'cb[3].zw',
};
[
  '_RGBControl',
  '_ColorIntensity',
  '_Distortion',
  '_DistortionFrequency',
  '_DistortionSpeed',
  '_DistortionIntensity',
  '_DistortionReverseIntensity',
  '_DistortionRandomSpeed',
  '_DistortionIntensityFrequency',
  '_DistortionOffset',
  '_DistortionRandomIntensity',
  '_Mask',
  '_MaskThreshold',
  '_MaskSmoothness',
  '_MaskEdgeMin',
  '_MasKEdgeOffset',
  '_MaskEdgeSmoothness',
].forEach((name, index) => {
  flowConstants[name] = `cb[${4 + Math.floor(index / 4)}].${'xyzw'[index % 4]}`;
});
export const flowLineUIProgram = flowLineFragment
  .slice(
    flowLineFragment.indexOf('void main(){') + 'void main(){'.length,
    flowLineFragment.lastIndexOf('}'),
  )
  .replace(
    /\b_\w+\b/g,
    (name) => flowConstants[name] ?? { _BaseTex: 'tex0', _MaskTex: 'tex1' }[name] ?? name,
  )
  .replace(/\bvertexColor\b/g, 'col')
  .replace(/\btime\b/g, 'clock.y')
  .replace('result=color;', 'frag=color;');
