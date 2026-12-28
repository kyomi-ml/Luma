// One triangle strip. Degenerate triangles separate the strands without a draw call per strand.
const vertex = `#version 300 es
uniform float phase, bass, thickness;
out vec4 dye;
void main(){
  int n=gl_VertexID%262;
  int i=clamp(n-2,0,257);
  float s=float(gl_VertexID/262)/111.;
  float u=float(i/2)/128.;
  float edge=float(i%2)-.5;
  float x=u+.045*cos(s*4.+u*7.+phase)*sin(u*3.141593);
  float env=pow(sin(u*2.89),1.25);
  float line=.285*sin(10.3*u-3.1*s+phase+.3)+.135*cos(16.*u+1.6*s+phase)+.29*(s-.5);
  float offset=env*line*(.92+.19*bass)+.072*sin(7.*u+4.*s);
  float y=.50+offset/(1.+.82*offset*offset);
  float glint=pow(.5+.5*cos(u*30.-2.8*s-.48*phase+2.),3.);
  float light=.49+.47*glint+.12*sin(17.*u+phase);
  float alpha=(.27+.54*pow(abs(sin(9.3*s+.6)),4.))*smoothstep(.0,.24,u);
  dye=vec4(vec3(light)*alpha,alpha);
  gl_Position=vec4(2.*x-1.,1.-2.*y+edge*thickness,0.,1.);
}`
const fragment = `#version 300 es
precision mediump float;
in vec4 dye;
out vec4 color;
void main(){color=dye;}`
export function createRibbon(canvas) {
  const gl = canvas.getContext('webgl2', {
    alpha: true,
    // On the main thread the glass can sample this canvas between two frames.
    // An OffscreenCanvas already exposes its last presented frame to the DOM.
    preserveDrawingBuffer: typeof document !== 'undefined',
    antialias: true,
    depth: false,
    stencil: false,
  })
  if (!gl) return null
  const program = gl.createProgram()
  if (!program) return null
  for (const [type, src] of [
    [gl.VERTEX_SHADER, vertex],
    [gl.FRAGMENT_SHADER, fragment],
  ]) {
    const shader = gl.createShader(type)
    if (!shader) {
      gl.deleteProgram(program)
      return null
    }
    gl.shaderSource(shader, src)
    gl.compileShader(shader)
    gl.attachShader(program, shader)
    gl.deleteShader(shader)
  }
  gl.linkProgram(program)
  if (!gl.getProgramParameter(program, gl.LINK_STATUS)) {
    gl.deleteProgram(program)
    return null
  }
  gl.useProgram(program)
  gl.enable(gl.BLEND)
  gl.blendFunc(gl.ONE, gl.ONE_MINUS_SRC_ALPHA)
  const phase = gl.getUniformLocation(program, 'phase'),
    bass = gl.getUniformLocation(program, 'bass'),
    thickness = gl.getUniformLocation(program, 'thickness')
  return {
    resize(w, h) {
      if (canvas.width !== w) canvas.width = w
      if (canvas.height !== h) canvas.height = h
      gl.viewport(0, 0, w, h)
      gl.uniform1f(thickness, Math.max(2.4 / h, 0.006))
    },
    draw(time, level) {
      gl.clear(gl.COLOR_BUFFER_BIT)
      gl.uniform1f(phase, time)
      gl.uniform1f(bass, level)
      gl.drawArrays(gl.TRIANGLE_STRIP, 0, 112 * 262)
    },
    dispose() {
      gl.deleteProgram(program)
    },
  }
}
