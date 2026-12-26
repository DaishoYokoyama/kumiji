// デモのサンプル。どれも { aspect, live, draw(context, width, height, 秒) } の形。

export function cat() {
  return {
    aspect: 1,
    live: true,
    draw(context, width, height, time) {
      context.setTransform(1, 0, 0, 1, 0, 0);
      context.fillStyle = "#fff";
      context.fillRect(0, 0, width, height);
      context.scale(width / 900, height / 900);
      context.strokeStyle = context.fillStyle = "#000";
      context.lineJoin = context.lineCap = "round";
      const sway = Math.sin(time * 1.6);
      const wave = Math.sin(time * 1.6 - 0.9);
      const blink = time % 3.4 > 3.2 ? 0.12 : 1;
      const twitch = time % 5 > 4.6 ? Math.sin(time * 40) * 10 : 0;

      const curve = (points, lineWidth = 7, closed = false) => {
        const at = (i) =>
          closed
            ? points[(i + points.length) % points.length]
            : points[Math.min(Math.max(i, 0), points.length - 1)];
        context.lineWidth = lineWidth;
        context.beginPath();
        context.moveTo(...points[0]);
        for (let i = 0; i < points.length - (closed ? 0 : 1); i++) {
          const [before, from, to, after] = [at(i - 1), at(i), at(i + 1), at(i + 2)];
          context.bezierCurveTo(
            from[0] + (to[0] - before[0]) / 6, from[1] + (to[1] - before[1]) / 6,
            to[0] - (after[0] - from[0]) / 6, to[1] - (after[1] - from[1]) / 6,
            ...to,
          );
        }
        context.stroke();
      };
      const oval = (x, y, rx, ry, fill) => {
        context.lineWidth = 7;
        context.beginPath();
        context.ellipse(x, y, rx, ry, 0, 0, Math.PI * 2);
        fill ? context.fill() : context.stroke();
      };

      curve([[375, 660], [370, 720], [280, 760], [220, 910]]);
      curve([[525, 660], [530, 720], [620, 760], [680, 910]]);
      curve([[370, 720], [450, 775], [530, 720]]);
      curve([[450, 775], [450, 910]], 5);
      curve([[410, 745], [395, 812], [450, 790], [505, 812], [490, 745]]);

      context.translate(450, 660);
      context.rotate(sway * 0.09);
      context.translate(-450, -660);
      curve([[250, 540], [215 + wave * 22, 640], [225 + wave * 45, 750]]);
      curve([[650, 540], [685 + wave * 22, 640], [675 + wave * 45, 750]]);
      curve([[270, 330], [255 + twitch, 150], [300 + twitch, 120], [370, 230]]);
      curve([[630, 330], [645, 150], [600, 120], [530, 230]]);
      curve([[370, 230], [450, 212], [530, 230]]);
      curve([[285, 195], [302 + twitch, 168], [335, 225]], 5);
      curve([[615, 195], [598, 168], [565, 225]], 5);
      curve([[270, 330], [235, 430], [250, 540], [330, 630], [450, 665], [570, 630], [650, 540], [665, 430], [630, 330]]);
      curve([[262, 400], [330, 320], [400, 390], [440, 310], [500, 390], [560, 320], [638, 400]]);
      for (const x of [360, 540]) {
        oval(x, 475, 34, 48 * blink);
        if (blink === 1) oval(x + 8 + sway * 9, 460, 12, 18, true);
      }
      const mouth = 8 + Math.max(0, Math.sin(time * 5)) * 16;
      curve([[405, 570], [430, 584 + mouth], [450, 570], [470, 584 + mouth], [495, 570]]);
      for (const side of [-1, 1]) {
        curve([[450 + side * 165, 556], [450 + side * 132, 548]], 5);
        curve([[450 + side * 160, 578], [450 + side * 128, 570]], 5);
      }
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
  if (!gl) throw new Error("このブラウザではWebGLを使えません");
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
    throw new Error("WebGLのサンプルを用意できませんでした");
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
    video.onerror = () => reject(new Error("この動画の形式は、このブラウザで再生できません"));
    video.load();
  });
  if (!video.videoWidth) throw new Error("映像が入っていないか、このブラウザで再生できない形式です");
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
