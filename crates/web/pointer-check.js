// Moves a real pointer down the right half of the page, where the job list sits in the jobs layout,
// then turns the wheel there. Each step waits two animation frames, so the average step time grows
// with the frames the page drops.
(async () => {
  const frames = () => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)));
  const time = async (steps, act) => {
    const start = performance.now();
    for (let step = 0; step < steps; step++) {
      act(step);
      await frames();
    }
    return Math.round(((performance.now() - start) / steps) * 10) / 10;
  };
  const x = Math.round(innerWidth * 0.75);
  const hoverMs = await time(60, (step) => mouse(JSON.stringify({ type: "mouseMoved", x, y: 90 + (step % 30) * 24 })));
  const wheelMs = await time(30, (step) =>
    mouse(JSON.stringify({ type: "mouseWheel", x, y: 400, deltaX: 0, deltaY: step % 2 ? -240 : 240 })),
  );
  return { hoverMs, wheelMs };
})()
