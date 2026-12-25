// oxlint-disable effecttsgo/node-builtin-import -- Runs at process start, before any Effect runtime exists.
import * as NodePath from "node:path";

const DEFAULT_DATA_FOLDER = ".slop-factory-electron";
/** Away from the ports of the everyday copy (13773) and the Dev copy (13873). */
const DEFAULT_PORT = "13973";

interface LaunchOptionsInput {
  readonly args: readonly string[];
  readonly env: Readonly<Record<string, string | undefined>>;
  readonly homeDirectory: string;
  readonly path: Pick<
    NodePath.PlatformPath,
    "isAbsolute" | "join" | "relative" | "resolve" | "sep"
  >;
  /** The real folder behind links, or the path itself when it does not exist yet. */
  readonly realPath: (path: string) => string;
  /** The folder and what is in it, down to the files of the server. Each can be a link of its own. */
  readonly written: (dataDirectory: string) => readonly string[];
  /** Whether a file has a second name somewhere, so that writing here writes there too. */
  readonly hasOtherName: (path: string) => boolean;
}

export type LaunchOptions =
  | { readonly dataDirectory: string; readonly port: string }
  | { readonly refused: string };

function readOption(args: readonly string[], name: string): string | undefined {
  const flag = `--${name}`;
  const index = args.findIndex((arg) => arg === flag || arg.startsWith(`${flag}=`));
  if (index === -1) return undefined;
  const arg = args[index]!;
  return arg === flag ? (args[index + 1] ?? "") : arg.slice(flag.length + 1);
}

function isInside(input: LaunchOptionsInput, folder: string, candidate: string): boolean {
  const relative = input.path.relative(folder, candidate);
  return (
    relative === "" ||
    (relative !== ".." &&
      !relative.startsWith(`..${input.path.sep}`) &&
      !input.path.isAbsolute(relative))
  );
}

/** The command line wins over the environment, which wins over this version's own defaults. */
export function resolveLaunchOptions(input: LaunchOptionsInput): LaunchOptions {
  const { path, homeDirectory } = input;
  const requestedFolder = readOption(input.args, "data-dir") ?? input.env.T3CODE_HOME?.trim();
  if (requestedFolder === "" && readOption(input.args, "data-dir") !== undefined) {
    return { refused: "--data-dir needs a folder." };
  }
  const dataDirectory = path.resolve(
    requestedFolder || path.join(homeDirectory, DEFAULT_DATA_FOLDER),
  );
  const everyday = path.join(homeDirectory, ".t3");
  const realEveryday = input.realPath(everyday);
  if (
    isInside(input, everyday, dataDirectory) ||
    input
      .written(dataDirectory)
      .some((written) => isInside(input, realEveryday, input.realPath(written)))
  ) {
    return {
      refused: `${dataDirectory} belongs to the everyday Slop Factory. Choose another folder with --data-dir.`,
    };
  }

  const database = path.join(dataDirectory, "userdata", "statev2.sqlite");
  if (input.hasOtherName(database)) {
    return { refused: `${database} is also a file somewhere else. Copy it instead.` };
  }

  const port = readOption(input.args, "port") ?? (input.env.T3CODE_PORT?.trim() || DEFAULT_PORT);
  const portNumber = Number(port);
  if (!/^\d+$/.test(port) || portNumber < 1 || portNumber > 65_535) {
    return { refused: `${port || "An empty value"} is not a port. Use --port with 1 to 65535.` };
  }
  return { dataDirectory, port };
}
