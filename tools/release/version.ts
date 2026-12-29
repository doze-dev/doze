// The version of a doze release: `0.4.0`, or `0.4.0-beta.1` for a beta. The tag is that with a `v` before it, and every file
// name has it as it is written here. doze compares versions with doze_module_proto::version, which takes the same two forms.
//
//   bun tools/release/version.ts 0.4.0-beta.1      for the release workflow: `version=` and `beta=`, a line each

export type Version = { full: string; beta: boolean };

/** The version, or nothing for text that is not one a release may have. */
export function version(text: string): Version | undefined {
  const m = /^(?:0|[1-9]\d*)(?:\.(?:0|[1-9]\d*)){2}(-beta\.[1-9]\d*)?$/.exec(text);
  return m ? { full: text, beta: m[1] !== undefined } : undefined;
}

if (import.meta.main) {
  const text = process.argv[2] ?? "";
  const v = version(text);
  if (!v) {
    console.error(`::error::'${text}' is not a version of doze: X.Y.Z, or X.Y.Z-beta.N for a beta`);
    process.exit(1);
  }
  console.log(`version=${v.full}\nbeta=${v.beta}`);
}
