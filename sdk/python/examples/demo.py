import os
import time

from iprogress import with_run

steps = int(os.environ.get("IPROGRESS_DEMO_STEPS", "20"))
delay = float(os.environ.get("IPROGRESS_DEMO_DELAY_MS", "500")) / 1000.0
title = os.environ.get("IPROGRESS_DEMO_TITLE", "Python SDK demo")

with with_run(title, total=steps, unit="steps") as run:
    print(f"run {run.id}: {title}")
    for step in range(1, steps + 1):
        time.sleep(delay)
        run.progress(step, steps, "steps", f"Rendered step {step} of {steps}")
        if step == (steps + 1) // 2:
            run.log("Halfway there")

print("completed")
