import { withRun } from "../dist/index.js";

const steps = Number(process.env.IPROGRESS_DEMO_STEPS ?? 20);
const delay = Number(process.env.IPROGRESS_DEMO_DELAY_MS ?? 500);
const title = process.env.IPROGRESS_DEMO_TITLE ?? "TypeScript SDK demo";

await withRun({ title, total: steps, unit: "steps" }, async (run) => {
  console.log(`run ${run.id}: ${title}`);
  for (let step = 1; step <= steps; step += 1) {
    await new Promise((resolve) => setTimeout(resolve, delay));
    run.progress(step, steps, "steps", `Rendered step ${step} of ${steps}`);
    if (step === Math.ceil(steps / 2)) run.log("Halfway there");
  }
});

console.log("completed");
