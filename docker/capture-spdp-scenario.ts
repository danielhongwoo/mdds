#!/usr/bin/env -S deno run --allow-run=docker --allow-read --allow-write
/**
 * mdds 예제 spdp 와 두 벤더의 shape_main 을 같은 도메인에서 실행하고 캡처와 로그를
 * captures/mdds-cyclone-fastdds/ 에 남긴다 (chapter9). 서로를 SPDP 로 발견하고, 떠나거나
 * 사라진 참가자를 지우는지 본다. 엔드포인트 매칭 (SEDP) 은 아직 없다.
 *
 *   ./capture-spdp-scenario.ts <이름>           예: ./capture-spdp-scenario.ts spdp-leave
 *   ./capture-spdp-scenario.ts --list          시나리오 이름 목록
 *   ./capture-spdp-scenario.ts --force <이름>  기존 결과를 덮어쓴다
 *
 * 시나리오:
 *   spdp-leave  mdds (mdds1), Cyclone 구독자, Fast DDS 발행자가 서로 발견한다. mdds 가 20초 뒤
 *               정상 종료하며 떠남을 알리고, 벤더는 8초 더 실행한다.
 *   spdp-lease  같은 셋을 시작한 뒤 10초에 Cyclone 을, 25초에 mdds 를 SIGKILL 로 강제 종료한다.
 *               Fast DDS 는 mdds 가 끝난 뒤 15초 더 실행한다.
 *
 * 결과 (호스트 경로. 컨테이너 안에서는 /captures/mdds-cyclone-fastdds/):
 *   <이름>.pcap          mdds1 eth0 의 udp, igmp
 *   <이름>.mdds.log      spdp 출력 (발견, 지움)
 *   <이름>.cyclone.log   Cyclone shape_main 출력과 discovery 트레이스 (Tracing/Category=discovery)
 *   <이름>.fastdds.log   Fast DDS shape_main 출력
 *
 * 전제: docker/ 에서 docker compose build tools 와
 *       docker compose up -d cyclone fastdds mdds1 을 마쳤다.
 * 런타임: Deno 2 (외부 모듈 없음). 권한은 docker 실행과 파일 읽기/쓰기뿐이다.
 */

// ---------------------------------------------------------------------------
// 시나리오 표
// ---------------------------------------------------------------------------

type Container = "mdds1" | "cyclone" | "fastdds";

interface Scenario {
  /** mdds 를 정상 종료하기까지의 초 (spdp --seconds). kill 이 있으면 그보다 길게 둔다. */
  mddsSeconds: number;
  /** 벤더를 시작한 뒤 몇 초에 무엇을 SIGKILL 하는가. 시각 순서다. */
  kills: { at: number; container: Container; process: string }[];
  /** mdds 가 끝난 뒤 벤더를 더 실행하는 초 */
  after: number;
}

const SCENARIOS: Record<string, Scenario> = {
  "spdp-leave": { mddsSeconds: 20, kills: [], after: 8 },
  "spdp-lease": {
    mddsSeconds: 60,
    kills: [
      { at: 10, container: "cyclone", process: "cyclone_shape" },
      { at: 25, container: "mdds1", process: "spdp" },
    ],
    after: 15,
  },
};

/** 참가자를 시작하는 명령 (도메인 0). 벤더는 chapter3 의 캡처와 같은 옵션이다. */
const MDDS = (seconds: number): string[] => [
  "spdp",
  "--interface",
  "172.28.0.20",
  "--seconds",
  String(seconds),
];
const CYCLONE = ["stdbuf", "-oL", "cyclone_shape", "-S", "-d", "0", "-t", "Square", "-x", "1"];
const FASTDDS = [
  "stdbuf",
  "-oL",
  "fastdds_shape",
  "-P",
  "-d",
  "0",
  "-t",
  "Square",
  "-c",
  "BLUE",
  "-x",
  "1",
  "--write-period",
  "100",
];
/** Cyclone 의 discovery 트레이스를 shape_main 출력과 같은 stdout 으로 (Cyclone 설정 Tracing). */
const CYCLONE_TRACE =
  "<Tracing><Category>discovery</Category><OutputFile>stdout</OutputFile></Tracing>";

/** 캡처하는 컨테이너. mdds 가 있는 쪽이다. */
const CAPTURE: Container = "mdds1";

// ---------------------------------------------------------------------------
// docker 호출
// ---------------------------------------------------------------------------

const DIR = "mdds-cyclone-fastdds";
const DOCKER_DIR = import.meta.dirname!; // compose.yaml 이 있는 곳
const HOST_OUT = `${DOCKER_DIR}/../captures/${DIR}`;
const OUT = `/captures/${DIR}`; // 컨테이너 안 경로 (바인드 마운트)

/** docker 명령 결과. ok 는 종료 코드 0 여부, stdout 은 앞뒤 공백을 지운 표준 출력이다. */
interface CommandResult {
  ok: boolean;
  stdout: string;
}

/** `docker compose <args>` 를 실행하고 결과를 돌려준다. stderr 는 그대로 터미널로 보낸다. */
async function compose(...args: string[]): Promise<CommandResult> {
  const { code, stdout } = await new Deno.Command("docker", {
    args: ["compose", ...args],
    cwd: DOCKER_DIR,
    stdout: "piped",
    stderr: "inherit",
  }).output();
  return { ok: code === 0, stdout: new TextDecoder().decode(stdout).trim() };
}

/** 컨테이너 안에서 명령을 실행하고 끝날 때까지 기다린다. -T: 스크립트라 TTY 가 없다. */
function exec(container: Container, ...cmd: string[]): Promise<CommandResult> {
  return compose("exec", "-T", container, ...cmd);
}

/** 컨테이너 안에서 명령을 띄워 두고 바로 돌아온다 (docker compose exec -d). */
async function spawn(container: Container, env: string[], ...cmd: string[]): Promise<void> {
  const envArgs = env.flatMap((e) => ["-e", e]);
  const { ok } = await compose("exec", "-T", "-d", ...envArgs, container, ...cmd);
  if (!ok) throw new Error(`failed to start in ${container}: ${cmd.join(" ")}`);
}

/** 명령의 stdout/stderr 를 컨테이너 안 로그 파일로 보낸다. 리다이렉트는 sh -c 안에서 한다. */
function logged(cmd: string[], log: string): string[] {
  return ["sh", "-c", `exec ${cmd.map(shQuote).join(" ")} > ${shQuote(log)} 2>&1`];
}

/** sh -c 문자열 안에 넣을 수 있게 작은따옴표로 감싼다. */
function shQuote(s: string): string {
  return /^[\w./=:-]+$/.test(s) ? s : `'${s.replaceAll("'", `'\\''`)}'`;
}

async function isRunning(container: Container, process: string): Promise<boolean> {
  return (await exec(container, "pgrep", "-x", process)).ok;
}

const sleep = (sec: number): Promise<void> => new Promise<void>((r) => setTimeout(r, sec * 1000));

function log(msg: string): void {
  const t = new Date().toTimeString().slice(0, 8);
  console.log(`[${t}] ${msg}`);
}

function fail(msg: string): never {
  console.error(`error: ${msg}`);
  Deno.exit(1);
}

async function exists(path: string): Promise<boolean> {
  try {
    await Deno.stat(path);
    return true;
  } catch (e) {
    if (e instanceof Deno.errors.NotFound) return false;
    throw e;
  }
}

const PROCESSES: [Container, string][] = [
  ["mdds1", "spdp"],
  ["mdds1", "tcpdump"],
  ["cyclone", "cyclone_shape"],
  ["fastdds", "fastdds_shape"],
];

/** 남아 있는 참가자 프로세스와 tcpdump 를 찾는다. */
async function leftovers(): Promise<string[]> {
  const found: string[] = [];
  for (const [c, p] of PROCESSES) {
    if (await isRunning(c, p)) found.push(`${c}:${p}`);
  }
  return found;
}

// ---------------------------------------------------------------------------
// 실행
// ---------------------------------------------------------------------------

async function main(args: string[]): Promise<void> {
  const names = Object.keys(SCENARIOS);
  const force = args.includes("--force");
  const argv = args.filter((a) => a !== "--force");
  if (argv[0] === "--list") {
    console.log(names.join("\n"));
    return;
  }
  if (argv.length !== 1 || !(argv[0] in SCENARIOS)) {
    console.error(`usage: capture-spdp-scenario.ts [--force] <scenario> | --list`);
    console.error(`scenarios: ${names.join(" ")}`);
    Deno.exit(2);
  }
  const name = argv[0];
  const s = SCENARIOS[name];
  const exts = ["pcap", "mdds.log", "cyclone.log", "fastdds.log"];

  // --- 사전 검사 ---
  for (const c of ["mdds1", "cyclone", "fastdds"]) {
    const { stdout } = await compose("ps", "-q", "--status", "running", c);
    if (!stdout) {
      fail(`container '${c}' is not running. Run: docker compose up -d cyclone fastdds mdds1`);
    }
  }
  const left = await leftovers();
  if (left.length) {
    fail(`processes from a previous run are still alive: ${left.join(" ")}`);
  }
  // 캡처는 커밋되는 참고 자료라 실수로 덮어쓰지 않는다.
  if (!force) {
    for (const ext of exts) {
      if (await exists(`${HOST_OUT}/${name}.${ext}`)) {
        fail(`captures/${DIR}/${name}.${ext} exists. Use --force to overwrite.`);
      }
    }
  }
  // 호스트에서 만든다 (컨테이너가 만들면 Linux 호스트에서는 root 소유가 된다)
  await Deno.mkdir(HOST_OUT, { recursive: true });
  log(`${name}: mdds ${s.mddsSeconds}s, kills ${JSON.stringify(s.kills)}, after ${s.after}s`);

  // 1. 캡처를 먼저 켠다. -U: 패킷마다 바로 쓰기, -Z root: 바인드 마운트에 쓰기
  await spawn(
    CAPTURE,
    [],
    "tcpdump",
    "-i",
    "eth0",
    "-U",
    "-Z",
    "root",
    "-w",
    `${OUT}/${name}.pcap`,
    "udp or igmp",
  );
  await sleep(1);

  // 2. mdds 가 먼저 공지를 시작하고, 2초 뒤 두 벤더를 시작한다.
  await spawn("mdds1", [], ...logged(MDDS(s.mddsSeconds), `${OUT}/${name}.mdds.log`));
  await sleep(2);
  await spawn(
    "cyclone",
    [`CYCLONEDDS_URI=${CYCLONE_TRACE}`],
    ...logged(CYCLONE, `${OUT}/${name}.cyclone.log`),
  );
  await spawn("fastdds", [], ...logged(FASTDDS, `${OUT}/${name}.fastdds.log`));
  log("vendors started");

  // 3. 정한 시각에 SIGKILL. SIGKILL 이라 떠남을 알리지 못한다 (lease 로만 지워진다).
  let elapsed = 0;
  for (const k of s.kills) {
    await sleep(k.at - elapsed);
    elapsed = k.at;
    await exec(k.container, "pkill", "-KILL", "-x", k.process);
    log(`killed ${k.container}:${k.process}`);
  }

  // 4. mdds 가 끝나기를 기다린 뒤 (정상 종료면 떠남을 알린다) 벤더를 더 실행한다.
  while (await isRunning("mdds1", "spdp")) await sleep(1);
  log("mdds exited");
  await sleep(s.after);

  // 5. 벤더를 SIGINT 로 끝낸다 (shape_main 은 SIGINT 만 처리한다). 떠남이 잡히게 기다린다.
  for (const [c, p] of [["cyclone", "cyclone_shape"], ["fastdds", "fastdds_shape"]] as const) {
    if (await isRunning(c, p)) await exec(c, "pkill", "-INT", "-x", p);
  }
  for (const [c, p] of [["cyclone", "cyclone_shape"], ["fastdds", "fastdds_shape"]] as const) {
    while (await isRunning(c, p)) await sleep(1);
  }
  await sleep(2);
  await exec(CAPTURE, "pkill", "-TERM", "-x", "tcpdump");
  await sleep(1);

  const still = await leftovers();
  if (still.length) console.error(`warning: still running after the scenario: ${still.join(" ")}`);

  for (const ext of exts) {
    const path = `${HOST_OUT}/${name}.${ext}`;
    const size = (await exists(path)) ? `${(await Deno.stat(path)).size} bytes` : "missing";
    console.log(`  captures/${DIR}/${`${name}.${ext}`.padEnd(26)} ${size}`);
  }
  log("done");
}

await main(Deno.args);
