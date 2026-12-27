"use strict";

// Движок загружается только при первом открытии локальной модели.
function renderModelPreview(container, src, filename) {
  const element = (tag, className = "") => {
    const el = document.createElement(tag);
    el.className = className;
    return el;
  };
  const root = element("div", "model-viewer");
  const status = element("p", "model-status");
  status.setAttribute("role", "status");
  status.textContent = tr("Загружаем модель…");
  root.append(status);
  container.replaceChildren(root);

  const request = new AbortController();
  const { signal } = request;
  const changes = new MutationObserver(() => {
    if (!root.isConnected) close();
  });
  changes.observe(document.body, { childList: true, subtree: true });

  function close() {
    changes.disconnect();
    request.abort();
  }

  class PreviewError extends Error {}

  async function readModel() {
    const url = new URL(src, location.href);
    const origin = window.MECODE_API ? new URL(window.MECODE_API).origin : location.origin;
    const localFile = url.origin === origin && /^\/api\/rooms\/[^/]+\/file$/.test(url.pathname);
    if (!localFile && !(url.protocol === "blob:" && url.origin === location.origin)) {
      throw new PreviewError(tr("Сохраните модель в папку проекта и откройте её оттуда."));
    }
    const response = await fetch(url, { signal, redirect: "error", referrerPolicy: "no-referrer" });
    if (!response.ok) throw new PreviewError(tr("Файл недоступен. Проверьте путь и права доступа к папке чата."));
    const limit = 32 * 1024 * 1024;
    const tooBig = new PreviewError(tr("Для просмотра нужна модель размером до 32 МБ."));
    if (Number(response.headers.get("content-length")) > limit) throw tooBig;
    const data = await response.arrayBuffer();
    if (data.byteLength > limit) throw tooBig;
    return data;
  }

  async function parse(T, data) {
    const ext = filename.split(/[?#]/)[0].split(".").pop().toLowerCase();
    if (ext === "obj") {
      // OBJLoader.parse не обращается к файлам mtllib.
      const scene = new T.OBJLoader().parse(new TextDecoder().decode(data));
      scene.traverse(item => {
        if (!item.isMesh) return;
        for (const mat of [item.material].flat()) {
          mat.side = T.DoubleSide;
          // OBJ без MTL по умолчанию белый. Сохраняем заданные в файле цвета вершин.
          if (!mat.vertexColors) mat.color.setHex(0x87a5cf);
        }
      });
      return { scene };
    }
    if (ext === "stl") {
      // STLLoader распознаёт ASCII только по «solid» со смещением 0–4 байта.
      // Для бинарного STL проверяем счётчик граней до выделения памяти.
      const binary = data.byteLength >= 84 && 84 + new DataView(data).getUint32(80, true) * 50 === data.byteLength;
      if (data.byteLength < 84 || (!binary && !new TextDecoder("ascii").decode(data.slice(0, 9)).includes("solid"))) {
        throw new PreviewError(tr("Неверная длина файла STL. Экспортируйте модель заново."));
      }
      const geometry = new T.STLLoader().parse(data);
      const vertexColors = !!geometry.attributes.color;
      const material = new T.MeshStandardMaterial({ color: vertexColors ? 0xffffff : 0x87a5cf, vertexColors, side: T.DoubleSide });
      return { scene: new T.Mesh(geometry, material) };
    }

    // Вложенные ресурсы только внутри glTF/GLB. Никаких запросов по адресам из модели.
    const external = new PreviewError(tr("Модель ссылается на другие файлы. Экспортируйте её в GLB со встроенными текстурами."));
    const imageURI = /^data:image\/(?:png|jpeg|webp|avif);base64,/i;
    const bufferURI = /^data:application\/(?:octet-stream|gltf-buffer);base64,/i;
    const manager = new T.LoadingManager();
    manager.setURLModifier(url => {
      if (!url.startsWith("blob:") && !imageURI.test(url)) throw external;
      return url;
    });
    const loader = new T.GLTFLoader(manager);
    loader.register(parser => {
      const { buffers = [], images = [], accessors = [], nodes = [] } = parser.json;
      if (buffers.some(b => b.uri !== undefined && !bufferURI.test(b.uri)) ||
          images.some(i => i.uri !== undefined && !imageURI.test(i.uri))) throw external;
      let total = 0;
      for (const { count } of accessors) {
        if (!Number.isSafeInteger(count) || count < 0 || (total += count) > 16000000) {
          throw new PreviewError(tr("Слишком много данных для предпросмотра. Попробуйте упрощённую модель."));
        }
      }
      if (nodes.length > 20000 || images.length > 128) throw new PreviewError(tr("Сцена слишком сложная для предпросмотра."));
      // CSP разрешает встроенные изображения через img, но не fetch(data:...) и fetch(blob:...).
      parser.textureLoader = new T.TextureLoader(manager);
      parser.fileLoader.load = (uri, done) => {
        if (!bufferURI.test(uri)) throw external;
        const raw = atob(uri.slice(uri.indexOf(",") + 1));
        const bytes = new Uint8Array(raw.length);
        for (let i = 0; i < bytes.length; i++) bytes[i] = raw.charCodeAt(i);
        done(bytes.buffer);
      };
      return { name: "MecodeEmbeddedResources" };
    });
    return loader.parseAsync(data, "");
  }

  function show(T, { scene: model, animations = [] }) {
    const sphere = new T.Box3().setFromObject(model).getBoundingSphere(new T.Sphere());
    const { center, radius } = sphere;
    if (!Number.isFinite(radius) || radius <= 0) throw new PreviewError(tr("В файле нет видимой геометрии."));
    const scene = new T.Scene();
    const key = new T.DirectionalLight(0xfff5e6, 2);
    key.position.set(-2, 5, 3);
    const rim = new T.DirectionalLight(0xbdd9ff, 1.8);
    rim.position.set(3, 1, -5);
    scene.add(model, new T.HemisphereLight(0xf6faff, 0x9ea3bc, 1.2), key, rim);

    const view = element("div", "model-stage");
    const bar = element("div", "model-controls");
    const canvas = element("canvas");
    canvas.tabIndex = 0;
    canvas.setAttribute("aria-label", tr("3D-модель. Стрелки поворачивают, плюс и минус меняют масштаб, Home возвращает исходный вид."));
    canvas.title = tr("Перетащите для поворота. Колесо меняет масштаб.");
    const context = canvas.getContext("webgl2", { antialias: true, alpha: true });
    if (!context) throw new PreviewError(tr("WebGL 2 недоступен. Проверьте аппаратное ускорение и драйвер видеокарты."));
    const renderer = new T.WebGLRenderer({ canvas, context, alpha: true, antialias: true });
    const camera = new T.PerspectiveCamera(36, 1, radius / 1000, radius * 200);
    const controls = new T.OrbitControls(camera, canvas);
    controls.minDistance = radius * 0.05;
    controls.maxDistance = radius * 100;
    let frame = 0, last = 0, playing = false, visible = true;
    let action, slider, mixer;
    function schedule() {
      if (!frame && !signal.aborted && visible) frame = requestAnimationFrame(draw);
    }
    function draw(now) {
      frame = 0;
      if (!visible || signal.aborted) return;
      if (playing) {
        mixer.update(last ? Math.min((now - last) / 1000, 0.1) : 0);
        last = now;
        slider.value = action.time;
        schedule();
      }
      renderer.render(scene, camera);
    }
    function fit() {
      const angle = camera.fov * Math.PI / 360;
      controls.target.copy(center);
      camera.position.set(0.45, 0.35, 1).setLength(radius * 1.1 / Math.sin(angle)).add(center);
      controls.update();
      schedule();
    }
    let fitted = false;
    function resize() {
      const w = view.clientWidth, h = view.clientHeight;
      if (!w || !h) return;
      const factor = Math.min(window.devicePixelRatio || 1, 2, 2560 / Math.max(w, h));
      renderer.setSize(Math.round(w * factor), Math.round(h * factor), false);
      camera.aspect = w / h;
      // Угол обзора по узкой стороне постоянен. Поворот и приближение сохраняются.
      camera.zoom = Math.min(1, camera.aspect);
      camera.updateProjectionMatrix();
      if (!fitted) fit();
      fitted = true;
      schedule();
    }
    const resizeObserver = new ResizeObserver(resize);
    const visibility = new IntersectionObserver(([entry]) => {
      visible = entry.isIntersecting;
      last = 0;
      schedule();
    });
    signal.addEventListener("abort", () => {
      cancelAnimationFrame(frame);
      resizeObserver.disconnect();
      visibility.disconnect();
      controls.dispose();
      mixer?.stopAllAction();
      renderer.dispose();
      renderer.forceContextLoss();
    }, { once: true });
    controls.addEventListener("change", schedule);
    const keys = {
      ArrowLeft: () => controls.rotateLeft(0.15), ArrowRight: () => controls.rotateLeft(-0.15),
      ArrowUp: () => controls.rotateUp(-0.15), ArrowDown: () => controls.rotateUp(0.15),
      "+": () => controls.dollyIn(0.8), "-": () => controls.dollyOut(0.8), Home: fit
    };
    canvas.addEventListener("keydown", e => {
      if (e.altKey || e.ctrlKey || e.metaKey || !Object.hasOwn(keys, e.key)) return;
      e.preventDefault();
      e.stopPropagation();
      keys[e.key]();
    });

    function button(label, d, fn) {
      const btn = element("button");
      btn.type = "button";
      btn.title = label;
      btn.setAttribute("aria-label", label);
      const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
      svg.setAttribute("aria-hidden", "true");
      svg.setAttribute("viewBox", "0 0 24 24");
      const path = document.createElementNS(svg.namespaceURI, "path");
      path.setAttribute("d", d);
      svg.append(path);
      btn.append(svg);
      btn.addEventListener("click", fn);
      bar.append(btn);
      return btn;
    }

    const clips = animations.filter(clip => Number.isFinite(clip.duration) && clip.duration > 0);
    if (clips.length) {
      mixer = new T.AnimationMixer(model);
      const play = "M6 4l13 8-13 8z";
      const toggle = button(tr("Воспроизвести анимацию"), play, () => {
        playing = !playing;
        last = 0;
        toggle.title = playing ? tr("Пауза") : tr("Воспроизвести анимацию");
        toggle.setAttribute("aria-label", toggle.title);
        toggle.querySelector("path").setAttribute("d", playing ? "M8 5v14M16 5v14" : play);
        schedule();
      });
      slider = element("input");
      slider.type = "range";
      slider.min = "0";
      slider.step = "any";
      slider.setAttribute("aria-label", tr("Время анимации в секундах"));
      slider.addEventListener("input", () => {
        action.time = Math.min(Number(slider.value), Number(slider.max) * 0.999999);
        mixer.update(0);
        schedule();
      });
      function select(clip) {
        action?.stop();
        action = mixer.clipAction(clip).reset().play();
        slider.max = clip.duration;
        slider.value = 0;
        mixer.update(0);
        schedule();
      }
      if (clips.length > 1) {
        const list = element("select");
        list.setAttribute("aria-label", tr("Выбрать анимацию"));
        clips.forEach((clip, i) => list.add(new Option(clip.name || tr("Анимация ") + (i + 1), i)));
        list.addEventListener("change", () => select(clips[list.selectedIndex]));
        bar.append(list);
      }
      bar.append(slider);
      select(clips[0]);
    } else {
      const hint = element("span");
      hint.textContent = tr("Тяните для поворота");
      bar.append(hint);
    }
    button(tr("Отдалить"), "M5 12h14", keys["-"]);
    button(tr("Приблизить"), "M5 12h14M12 5v14", keys["+"]);
    button(tr("Вписать модель"), "M4 9V4h5m6 0h5v5m0 6v5h-5m-6 0H4v-5", fit);
    view.append(canvas);
    root.replaceChildren(view, bar);
    resizeObserver.observe(view);
    visibility.observe(view);
    resize();
  }

  Promise.all([import("./vendor/three-model.js"), readModel()]).then(async ([T, data]) => {
    if (signal.aborted) return;
    const model = await parse(T, data);
    if (!signal.aborted) show(T, model);
  }).catch(error => {
    if (signal.aborted) return;
    close();
    status.textContent = error instanceof PreviewError ? error.message :
      tr("Не удалось показать модель. Проверьте формат или экспортируйте её в GLB без сжатия.");
    root.replaceChildren(status);
  });
  return close;
}
