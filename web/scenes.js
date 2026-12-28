// Samples for the demo, each shaped like { aspect, live, draw(context, width, height, seconds) }.

export function mona() {
  return {
    aspect: 1,
    live: true,
    draw(context, width, height, time) {
      context.setTransform(1, 0, 0, 1, 0, 0);
      context.fillStyle = "#fff";
      context.fillRect(0, 0, width, height);
      context.scale(width / 900, height / 900);
      context.strokeStyle = "#000";
      context.lineJoin = context.lineCap = "round";
      const sway = Math.sin(time * 1.6);
      const wave = Math.sin(time * 6.4);
      const laugh = Math.max(0, Math.sin(time * 5));

      const stroke = (path, lineWidth = 8) => {
        context.lineWidth = lineWidth;
        context.stroke(new Path2D(path));
      };

      // Draw the arm first: the white fill of the body hides where they join.
      context.translate(570, 610);
      context.rotate(0.12 + wave * 0.14);
      stroke("M-10 -30C60 -50 115 -100 145 -170C165 -220 230 -195 212 -140C185 -55 110 20 10 55");
      context.rotate(-0.12 - wave * 0.14);
      context.translate(-570, -610);

      context.fill(new Path2D("M330 520C270 600 255 700 270 800L630 800C645 700 630 600 570 520Z"));
      stroke("M330 520C270 600 255 700 270 800C240 870 290 885 350 885C430 885 450 860 450 800C450 860 470 885 550 885C610 885 660 870 630 800C640 740 637 700 625 655");
      stroke("M450 720L450 800");
      stroke("M345 610C320 660 330 720 375 730C410 734 420 700 400 670");

      context.translate(450, 530);
      context.rotate(sway * 0.07);
      context.translate(-450, -530);
      const head = new Path2D("M450 540C240 540 190 430 200 330C205 265 240 215 262 190L320 60L400 170L500 170L580 60L638 190C660 215 695 265 700 330C710 430 660 540 450 540Z");
      context.fill(head);
      stroke(head);
      stroke("M385 290L320 325", 12);
      stroke("M515 290L580 325", 12);
      stroke(`M385 375L515 375L450 ${450 + laugh * 45}Z`);
    },
  };
}

const VERTEX = "attribute vec2 p;void main(){gl_Position=vec4(p,0.,1.);}";
const FRAGMENT = `precision highp float;
uniform vec2 size;uniform float time;
mat2 turn(float a){float c=cos(a),s=sin(a);return mat2(c,-s,s,c);}
float field(vec3 p){
  p.xz*=turn(time*.7);p.xy*=turn(time*.45);
  float ring=length(vec2(length(p.xz)-1.15,p.y))-.42;
  vec3 q=abs(p)-.52;
  float box=length(max(q,0.))+min(max(q.x,max(q.y,q.z)),0.)-.04;
  return min(ring,box);
}
void main(){
  vec2 uv=(gl_FragCoord.xy*2.-size)/size.y;
  vec3 from=vec3(0.,0.,-4.2),ray=normalize(vec3(uv,2.1));
  float far=0.;bool hit=false;
  for(int i=0;i<72;i++){float d=field(from+ray*far);if(d<.002){hit=true;break;}far+=d;if(far>8.)break;}
  float shade=1.;
  if(hit){
    vec3 p=from+ray*far;vec2 e=vec2(.002,0.);
    vec3 n=normalize(vec3(field(p+e.xyy)-field(p-e.xyy),field(p+e.yxy)-field(p-e.yxy),field(p+e.yyx)-field(p-e.yyx)));
    shade=.06+.86*max(dot(n,normalize(vec3(-.5,.8,-.6))),0.);
  }
  gl_FragColor=vec4(vec3(shade),1.);
}`;

export function solid() {
  const canvas = document.createElement("canvas");
  canvas.width = canvas.height = 480;
  const gl = canvas.getContext("webgl");
  if (!gl) throw new Error("This browser does not support WebGL");
  const program = gl.createProgram();
  for (const [kind, source] of [[gl.VERTEX_SHADER, VERTEX], [gl.FRAGMENT_SHADER, FRAGMENT]]) {
    const shader = gl.createShader(kind);
    gl.shaderSource(shader, source);
    gl.compileShader(shader);
    gl.attachShader(program, shader);
  }
  gl.bindAttribLocation(program, 0, "p");
  gl.linkProgram(program);
  if (!gl.getProgramParameter(program, gl.LINK_STATUS)) {
    throw new Error("Could not set up the WebGL sample");
  }
  gl.useProgram(program);
  gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer());
  gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 3, -1, -1, 3]), gl.STATIC_DRAW);
  gl.enableVertexAttribArray(0);
  gl.vertexAttribPointer(0, 2, gl.FLOAT, false, 0, 0);
  gl.uniform2f(gl.getUniformLocation(program, "size"), canvas.width, canvas.height);
  const clock = gl.getUniformLocation(program, "time");
  return {
    aspect: 1,
    live: true,
    draw(context, width, height, time) {
      gl.uniform1f(clock, time);
      gl.drawArrays(gl.TRIANGLES, 0, 3);
      context.setTransform(1, 0, 0, 1, 0, 0);
      context.drawImage(canvas, 0, 0, width, height);
    },
    close: () => gl.getExtension("WEBGL_lose_context")?.loseContext(),
  };
}

function still(element, width, height) {
  return {
    aspect: width / height,
    live: false,
    draw(context, w, h) {
      context.setTransform(1, 0, 0, 1, 0, 0);
      context.clearRect(0, 0, w, h);
      context.drawImage(element, 0, 0, w, h);
    },
  };
}

export async function picture(url) {
  const image = new Image();
  image.src = url;
  await image.decode();
  return still(image, image.naturalWidth, image.naturalHeight);
}

export async function movie(url) {
  const video = document.createElement("video");
  Object.assign(video, { src: url, muted: true, loop: true, playsInline: true });
  await new Promise((resolve, reject) => {
    video.onloadeddata = resolve;
    video.onerror = () => reject(new Error("This browser cannot play this video format"));
    video.load();
  });
  if (!video.videoWidth) throw new Error("The file has no video, or this browser cannot play its format");
  return {
    ...still(video, video.videoWidth, video.videoHeight),
    live: true,
    video,
    close() {
      video.pause();
      video.removeAttribute("src");
      video.load();
    },
  };
}
