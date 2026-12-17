"use strict";
const canvas = document.querySelector("#model");
const statusLine = document.querySelector("#model-status");
async function start() {
  const gl = canvas.getContext("webgl2", { preserveDrawingBuffer: true });
  if (!gl) {
    statusLine.textContent = statusLine.dataset.unavailable;
    return;
  }
  const response = await fetch(location.pathname.replace(/model$/, "mesh"), {
    mode: "same-origin", cache: "no-store", redirect: "error"
  });
  if (!response.ok) throw Error();
  const data = new Float32Array(await response.arrayBuffer());
  if (!data.length || data.length % 9) throw Error();
  const program = gl.createProgram();
  function attach(type, source) {
    const shader = gl.createShader(type);
    gl.shaderSource(shader, source);
    gl.compileShader(shader);
    if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS)) throw Error();
    gl.attachShader(program, shader);
    gl.deleteShader(shader);
  }
  attach(gl.VERTEX_SHADER, `#version 300 es
    layout(location=0) in vec3 point;
    uniform vec2 angle, scale;
    out vec3 position;
    void main(){
      vec2 c=cos(angle), s=sin(angle);
      position=point;
      position.xz=mat2(c.x,-s.x,s.x,c.x)*position.xz;
      position.yz=mat2(c.y,s.y,-s.y,c.y)*position.yz;
      gl_Position=vec4(position.xy*scale,-position.z,1.);
    }`);
  attach(gl.FRAGMENT_SHADER, `#version 300 es
    precision highp float;
    in vec3 position;
    out vec4 color;
    void main(){
      vec3 n=normalize(cross(dFdx(position),dFdy(position)));
      float light=abs(dot(n,normalize(vec3(-0.35,0.55,1.))));
      color=vec4(vec3(.35,.48,.5)+vec3(.64,.51,.44)*light,1.);
    }`);
  gl.linkProgram(program);
  if (!gl.getProgramParameter(program, gl.LINK_STATUS)) throw Error();
  gl.useProgram(program);
  gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer());
  gl.bufferData(gl.ARRAY_BUFFER, data, gl.STATIC_DRAW);
  gl.enableVertexAttribArray(0);
  gl.vertexAttribPointer(0, 3, gl.FLOAT, false, 0, 0);
  gl.enable(gl.DEPTH_TEST);
  gl.clearColor(.08,.19,.2,1);
  const angle = gl.getUniformLocation(program, "angle");
  const scale = gl.getUniformLocation(program, "scale");
  let yaw = 0, pitch = 0, zoom = 1;
  function draw() {
    zoom = Math.min(10, Math.max(.3, zoom));
    const {width, height} = canvas;
    const size = Math.min(width,height)*1.5*zoom;
    gl.viewport(0,0,width,height);
    gl.uniform2f(angle,yaw,pitch);
    gl.uniform2f(scale,size/width,size/height);
    gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);
    gl.drawArrays(gl.TRIANGLES,0,data.length/3);
  }
  function resize() {
    const ratio = Math.min(devicePixelRatio,2);
    canvas.width = Math.max(1, canvas.clientWidth*ratio);
    canvas.height = Math.max(1, canvas.clientHeight*ratio);
    draw();
  }
  resize();
  if (gl.getError() !== gl.NO_ERROR) throw Error();
  new ResizeObserver(resize).observe(canvas);
  canvas.addEventListener("pointerdown", e => canvas.setPointerCapture(e.pointerId));
  canvas.addEventListener("pointermove", e => {
    if (!canvas.hasPointerCapture(e.pointerId)) return;
    yaw += e.movementX*.012;
    pitch += e.movementY*.012;
    draw();
  });
  canvas.addEventListener("wheel", e => {
    e.preventDefault();
    zoom *= Math.exp(-e.deltaY*.001);
    draw();
  }, {passive:false});
  const operations = {
    left: () => yaw -= .3, right: () => yaw += .3,
    up: () => pitch -= .3, down: () => pitch += .3,
    in: () => zoom *= 1.25, out: () => zoom /= 1.25,
    reset: () => {yaw = pitch = 0; zoom = 1;}
  };
  for (const button of document.querySelectorAll("#model-tools button")) {
    button.onclick = () => { operations[button.dataset.op](); draw(); };
  }
  canvas.dataset.triangles = String(data.length / 9);
  statusLine.textContent = statusLine.dataset.ready;
}
start().catch(() => {
  statusLine.textContent = statusLine.dataset.error;
});
