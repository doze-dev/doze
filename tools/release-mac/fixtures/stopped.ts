// What ticket.test.ts presses Ctrl-C on: the real clean-up, in a process of its own, stopped in the middle of a command.
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { asOwner, type Run, Stopped, stoppable } from "../apple";
import { image, imageHolds, pack, within } from "../bundle";
import { temp } from "../fake";
import type { App } from "../rules";

const app: App = { name: "T.app", zip: "T.app.zip", image: "T.dmg", volume: "t", identifier: "t", imageIdentifier: "t" };
/** A command that takes long, and a line that says the key may be pressed. */
const long = () => asOwner(["sh", "-c", "echo now; exec sleep 30"], true);

stoppable();
try {
  if (process.argv[2] === "apple") within("ticket.", (dir) => (writeFileSync(join(dir, "x"), "x"), long()));
  else {
    const [dir, made] = [temp(), join(temp(), app.name)];
    mkdirSync(join(made, "Contents"), { recursive: true });
    writeFileSync(join(made, "Contents/x"), "x");
    pack(asOwner, made, join(dir, app.zip));
    image(asOwner, made, app, join(dir, app.image));
    const run: Run = (cmd, show, to) => (cmd[0] === "ditto" ? long() : asOwner(cmd, show, to));
    imageHolds(run, dir, app);
  }
} catch (e) {
  process.exit(e instanceof Stopped ? 130 : 1);
}
