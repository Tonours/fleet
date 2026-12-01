// Exists for updates from the TypeScript fleet: its `fleet update` runs
// `node <new root>/src/service/main.ts activate` after `herdr plugin update`.
// It may be dropped once no TypeScript install remains (ADR 0012).
import { join } from "node:path";

const service = join(import.meta.dirname, "..", "..", "bin", "fleet-service");

process.execve(service, [service, ...process.argv.slice(2)], process.env);
