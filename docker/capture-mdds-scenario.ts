#!/usr/bin/env -S deno run --allow-run=docker --allow-read --allow-write
/**
 * mdds 예제 shapes 의 시나리오 하나를 mdds 컨테이너에서 실행하고 캡처와 로그를 captures/mdds-mdds/ 에 남긴다.
 * 디스커버리가 없는 chapter8 의 best-effort 전송이다. 받는 쪽 로케이터를 명령행에 직접 적는다.
 *
 *   ./capture-mdds-scenario.ts <이름>           예: ./capture-mdds-scenario.ts unicast
 *   ./capture-mdds-scenario.ts --list          시나리오 이름 목록
 *   ./capture-mdds-scenario.ts --force <이름>  기존 결과를 덮어쓴다
 *
 * 시나리오:
 *   unicast    mdds1 에 구독자 하나, mdds2 가 172.28.0.20:7411 로 발행한다.
 *   multicast  mdds1 에 구독자 둘 (participantId 0, 1), mdds3 에 구독자 하나,
 *              mdds2 가 239.255.0.1:7401 로 발행한다.
 *
 * 결과 (호스트 경로. 컨테이너 안에서는 /captures/mdds-mdds/):
 *   captures/mdds-mdds/<이름>.pcap        mdds1 eth0 의 udp, igmp
 *   captures/mdds-mdds/<이름>.pub.log     발행자 출력
 *   captures/mdds-mdds/<이름>.sub.log     첫 구독자 출력. 둘째, 셋째는 .sub2.log, .sub3.log
 *
 * 전제: docker/ 에서 docker compose build tools 와 docker compose up -d mdds1 mdds2 mdds3 를 마쳤다.
 * 런타임: Deno 2 (외부 모듈 없음). 권한은 docker 실행과 파일 읽기/쓰기뿐이다.
 */

// ---------------------------------------------------------------------------
// 시나리오 표
// ---------------------------------------------------------------------------

type Container = "mdds1" | "mdds2" | "mdds3";

/** 컨테이너의 eth0 주소 (compose.yaml). shapes 의 --interface 로 준다. */
const ADDRESS: Record<Container, string> = {
  mdds1: "172.28.0.20",
  mdds2: "172.28.0.21",
  mdds3: "172.28.0.22",
};

interface Scenario {
  /** 구독자를 띄울 컨테이너. 같은 컨테이너를 두 번 적으면 그 안에 둘을 띄운다. */
  subs: Container[];
  /** 발행 컨테이너 */
  pub: Container;
  /** 발행자의 로케이터 옵션 (--peer IP:PORT 또는 --multicast) */
  target: string[];
}

const SCENARIOS: Record<string, Scenario> = {
  "unicast": { subs: ["mdds1"], pub: "mdds2", target: ["--peer", "172.28.0.20:7411"] },
  "multicast": { subs: ["mdds1", "mdds1", "mdds3"], pub: "mdds2", target: ["--multicast"] },
};

/** 캡처하는 컨테이너. 구독자가 있는 쪽이다. */
const CAPTURE: Container = "mdds1";
/** 구독자가 스스로 끝나기까지의 초. 발행 (10번, 100ms 간격) 이 끝날 만큼 둔다. */
const SUB_SECONDS = 6;

// ---------------------------------------------------------------------------
// docker 호출
// ---------------------------------------------------------------------------

const DOCKER_DIR = import.meta.dirname!; // compose.yaml 이 있는 곳
const HOST_OUT = `${DOCKER_DIR}/../captures/mdds-mdds`;
const OUT = "/captures/mdds-mdds"; // 컨테이너 안 경로 (바인드 마운트)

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
async function spawn(container: Container, ...cmd: string[]): Promise<void> {
  const { ok } = await compose("exec", "-T", "-d", container, ...cmd);
  if (!ok) throw new Error(`failed to start in ${container}: ${cmd.join(" ")}`);
}

/**
 * shapes 를 실행하고 stdout/stderr 를 컨테이너 안 로그 파일로 보낸다. 리다이렉트는 컨테이너 안에서
 * 해야 하므로 sh -c 를 거친다. Rust 의 stdout 은 줄 단위로 버퍼링하므로 stdbuf 가 필요 없다.
 */
function shapesLine(args: string[], log: string): string {
  return `exec shapes ${args.map(shQuote).join(" ")} > ${shQuote(log)} 2>&1`;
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

const CONTAINERS: Container[] = ["mdds1", "mdds2", "mdds3"];

/** 남아 있는 shapes 와 tcpdump 를 찾는다. */
async function leftovers(): Promise<string[]> {
  const found: string[] = [];
  for (const c of CONTAINERS) {
    for (const p of ["shapes", "tcpdump"]) {
      if (await isRunning(c, p)) found.push(`${c}:${p}`);
    }
  }
  return found;
}

/** 구독자 로그 파일 이름. 첫째는 sub.log, 그다음은 sub2.log, sub3.log. */
function subLog(index: number): string {
  return index === 0 ? "sub.log" : `sub${index + 1}.log`;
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
    console.error(`usage: capture-mdds-scenario.ts [--force] <scenario> | --list`);
    console.error(`scenarios: ${names.join(" ")}`);
    Deno.exit(2);
  }
  const name = argv[0];
  const s = SCENARIOS[name];
  const exts = ["pcap", "pub.log", ...s.subs.map((_, i) => subLog(i))];

  // --- 사전 검사 ---
  for (const c of CONTAINERS) {
    const { stdout } = await compose("ps", "-q", "--status", "running", c);
    if (!stdout) {
      fail(`container '${c}' is not running. Run: docker compose up -d mdds1 mdds2 mdds3`);
    }
  }
  const left = await leftovers();
  if (left.length) {
    fail(
      `processes from a previous run are still alive: ${left.join(" ")}\n` +
        `  stop them first, e.g.: docker compose exec mdds1 pkill -INT -x shapes`,
    );
  }
  // 캡처는 커밋되는 참고 자료라 실수로 덮어쓰지 않는다.
  if (!force) {
    for (const ext of exts) {
      if (await exists(`${HOST_OUT}/${name}.${ext}`)) {
        fail(`captures/mdds-mdds/${name}.${ext} exists. Use --force to overwrite.`);
      }
    }
  }
  // 호스트에서 만든다 (컨테이너가 만들면 Linux 호스트에서는 root 소유가 된다)
  await Deno.mkdir(HOST_OUT, { recursive: true });

  log(`${name}: subs=${s.subs.join(",")} pub=${s.pub} ${s.target.join(" ")}`);

  // 1. 캡처를 먼저 켠다. 구독자의 IGMP 가입부터 잡힌다.
  //    -U: 패킷마다 바로 쓰기, -Z root: 권한을 낮추다 바인드 마운트에 못 쓰는 문제 방지
  await spawn(
    CAPTURE,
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

  // 2. 구독자. 같은 컨테이너의 둘째는 participantId 1 이 되도록 차례로 띄운다.
  for (const [i, c] of s.subs.entries()) {
    const sub = ["sub", "--interface", ADDRESS[c], "--seconds", String(SUB_SECONDS)];
    await spawn(c, "sh", "-c", shapesLine(sub, `${OUT}/${name}.${subLog(i)}`));
    await sleep(0.5);
  }
  await sleep(1);

  // 3. 발행자. 10번, 100ms 간격 (shapes 기본값). 끝날 때까지 기다린다.
  log("publisher start");
  const pub = ["pub", "--interface", ADDRESS[s.pub], ...s.target];
  const { ok } = await exec(s.pub, "sh", "-c", shapesLine(pub, `${OUT}/${name}.pub.log`));
  if (!ok) console.error("warning: publisher exited with an error (see pub.log)");

  // 4. 구독자는 SUB_SECONDS 뒤 스스로 끝나며 소켓을 닫는다 (IGMP leave 가 잡힌다).
  for (const c of new Set(s.subs)) {
    while (await isRunning(c, "shapes")) await sleep(1);
  }
  log("subscribers exited");

  // 5. leave 재전송까지 잡히게 기다린 뒤 tcpdump 를 끝낸다 (SIGTERM 이면 파일을 닫고 끝난다).
  await sleep(3);
  await exec(CAPTURE, "pkill", "-TERM", "-x", "tcpdump");
  await sleep(1);

  const still = await leftovers();
  if (still.length) console.error(`warning: still running after the scenario: ${still.join(" ")}`);

  // 결과 요약
  for (const ext of exts) {
    const path = `${HOST_OUT}/${name}.${ext}`;
    const size = (await exists(path)) ? `${(await Deno.stat(path)).size} bytes` : "missing";
    console.log(`  captures/mdds-mdds/${`${name}.${ext}`.padEnd(24)} ${size}`);
  }
  log("done");
}

await main(Deno.args);
