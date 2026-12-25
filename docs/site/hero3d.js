import * as THREE from '../assets/three.module.min.js';

const stage = document.getElementById('hero-stage');
const ringEl = document.getElementById('poster-ring');
const canvas = document.getElementById('poster-canvas');

if (stage && ringEl && canvas) {
  const reduced = window.matchMedia && window.matchMedia('(prefers-reduced-motion: reduce)').matches;
  const finePointer = window.matchMedia && window.matchMedia('(hover: hover) and (pointer: fine)').matches;

  let renderer;
  try {
    renderer = new THREE.WebGLRenderer({ canvas, alpha: true, antialias: true, powerPreference: 'high-performance' });
  } catch (error) {
    renderer = null;
  }

  if (renderer) {
    renderer.setClearColor(0x000000, 0);
    renderer.setPixelRatio(Math.min(window.devicePixelRatio || 1, 1.7));
    renderer.toneMapping = THREE.NoToneMapping;

    const scene = new THREE.Scene();
    const camera = new THREE.PerspectiveCamera(37, 1, 0.1, 80);
    camera.position.set(0, 0, 10.6);
    camera.lookAt(0, 0, 0);

    const posters = [
      'assets/posters/killing-castro.webp',
      'assets/posters/odyssee.webp',
      'assets/posters/spiderman.webp',
      'assets/posters/toystory.webp',
      'assets/posters/supergirl.webp',
      'assets/posters/disclosure.webp',
      'assets/posters/michael.webp',
      'assets/posters/mario.webp'
    ];

    let failed = false;
    const manager = new THREE.LoadingManager();
    manager.onError = () => { failed = true; };

    const loader = new THREE.TextureLoader(manager);
    const ring = new THREE.Group();
    ring.rotation.x = 0.17;
    ring.rotation.z = 0.015;
    scene.add(ring);

    const radius = 3.15;
    const cardW = 1.78;
    const cardH = 2.67;
    const cardD = 0.075;
    const maxAniso = Math.min(8, renderer.capabilities.getMaxAnisotropy());
    const cardGeometry = new THREE.BoxGeometry(cardW, cardH, cardD);
    const sideMaterial = new THREE.MeshBasicMaterial({ color: 0x1B1309 });

    posters.forEach((url, index) => {
      const texture = loader.load(url);
      texture.colorSpace = THREE.SRGBColorSpace;
      texture.anisotropy = maxAniso;
      const front = new THREE.MeshBasicMaterial({ map: texture, toneMapped: false });
      // Seen from behind, a poster stays a poster, only darker.
      const backMaterial = new THREE.MeshBasicMaterial({ map: texture, color: 0x5C5650, toneMapped: false });
      const mesh = new THREE.Mesh(cardGeometry, [sideMaterial, sideMaterial, sideMaterial, sideMaterial, front, backMaterial]);
      const theta = (index / posters.length) * Math.PI * 2;
      mesh.position.set(Math.sin(theta) * radius, Math.sin(theta * 2.0) * 0.1, Math.cos(theta) * radius);
      mesh.rotation.y = theta;
      ring.add(mesh);
    });

    const particleCount = window.innerWidth < 760 ? 260 : 520;
    const positions = new Float32Array(particleCount * 3);
    const colors = new Float32Array(particleCount * 3);
    const palette = [new THREE.Color(0xE7B66C), new THREE.Color(0x61CCFF), new THREE.Color(0xB875FF)];
    for (let i = 0; i < particleCount; i++) {
      const angle = Math.random() * Math.PI * 2;
      const distance = 4.2 + Math.random() * 5.2;
      positions[i * 3] = Math.cos(angle) * distance;
      positions[i * 3 + 1] = (Math.random() - 0.5) * 8.4;
      positions[i * 3 + 2] = Math.sin(angle) * distance - 1.2;
      const c = palette[Math.floor(Math.random() * palette.length)];
      colors[i * 3] = c.r;
      colors[i * 3 + 1] = c.g;
      colors[i * 3 + 2] = c.b;
    }
    const particlesGeometry = new THREE.BufferGeometry();
    particlesGeometry.setAttribute('position', new THREE.BufferAttribute(positions, 3));
    particlesGeometry.setAttribute('color', new THREE.BufferAttribute(colors, 3));
    const particles = new THREE.Points(particlesGeometry, new THREE.PointsMaterial({
      size: 0.022, vertexColors: true, transparent: true, opacity: 0.6, depthWrite: false, blending: THREE.AdditiveBlending
    }));
    scene.add(particles);

    const pointer = { x: 0, y: 0 };
    const pointerTarget = { x: 0, y: 0 };
    if (finePointer && !reduced) {
      stage.addEventListener('pointermove', (event) => {
        const r = stage.getBoundingClientRect();
        pointerTarget.x = (event.clientX - r.left) / r.width - 0.5;
        pointerTarget.y = (event.clientY - r.top) / r.height - 0.5;
      });
      stage.addEventListener('pointerleave', () => { pointerTarget.x = 0; pointerTarget.y = 0; });
    }

    let ready = false;
    manager.onLoad = () => {
      if (failed) return;
      ready = true;
      renderer.compile(scene, camera);
      renderer.render(scene, camera);
      stage.classList.add('is-webgl');
      ringEl.classList.add('is-ready');
    };

    const resize = () => {
      const width = Math.max(1, stage.clientWidth);
      const height = Math.max(1, stage.clientHeight);
      renderer.setSize(width, height, false);
      camera.aspect = width / height;
      camera.position.z = Math.max(9.4, Math.hypot(3.65, 3.65 / (Math.tan(THREE.MathUtils.degToRad(18.5)) * camera.aspect)));
      camera.lookAt(0, 0, 0);
      camera.updateProjectionMatrix();
    };
    resize();
    if ('ResizeObserver' in window) new ResizeObserver(resize).observe(stage);

    let visible = true;
    if ('IntersectionObserver' in window) {
      new IntersectionObserver((entries) => {
        entries.forEach((entry) => { visible = entry.isIntersecting; });
      }, { rootMargin: '80px' }).observe(stage);
    }

    const clock = new THREE.Clock();
    let angle = 0;
    const tick = () => {
      requestAnimationFrame(tick);
      if (!ready || !visible) return;
      const dt = Math.min(clock.getDelta(), 0.05);
      const paused = reduced || document.documentElement.classList.contains('motion-paused');
      if (!paused) {
        angle += dt * 0.105;
        particles.rotation.y -= dt * 0.018;
        particles.rotation.z += dt * 0.006;
      }
      pointer.x += (pointerTarget.x - pointer.x) * 0.08;
      pointer.y += (pointerTarget.y - pointer.y) * 0.08;
      ring.rotation.y = angle + pointer.x * 0.28;
      ring.rotation.x = 0.17 - pointer.y * 0.14;
      ring.position.y = Math.sin(angle * 0.7) * 0.045;
      renderer.render(scene, camera);
    };
    tick();
  }
}
