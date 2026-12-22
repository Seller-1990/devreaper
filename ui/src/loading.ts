// Pick once per visit or scan. A data refresh must never switch the line mid-read.
const lines = {
  boot: [
    ['本机服务，收到请回答。', 'Local service, do you copy?'],
    ['等本机回一声「在」。', 'Waiting for a hello from your machine.'],
    ['敲敲本机服务的门…', 'Knocking on the local service’s door…'],
  ],
  overview: [
    ['「就 build 一下」，这一下有多大？', 'How big is “just one quick build”?'],
    ['缓存省了时间，花了多少空间？', 'Caches save time. What do they cost in disk space?'],
    ['依赖、缓存、临时文件，这次谁最占地方？', 'What takes up the most room this time? Dependencies, caches or temp files?'],
    ['这次谁更重，node_modules 还是 target？', 'Which weighs more this time, node_modules or target?'],
    ['说好只用一次的文件，还在盘里吗？', 'Did those one-off files stick around?'],
  ],
  tmp: [
    ['谁在 /tmp 里办了长期入住？', 'Who booked a long stay in /tmp?'],
    ['「临时」到底是多久？', 'How long is “temporary”, exactly?'],
    ['程序收工了，临时文件也走了吗？', 'The process clocked out. Did its temp files?'],
  ],
  envs: [
    ['一个项目，到底养了几个 .venv？', 'How many .venvs does one project need?'],
    ['代码只改了两行，编译产物呢？', 'Two lines changed. How big is the build now?'],
    ['「就装个依赖」，这一装是多少个 G？', 'How many gigs did “just one dependency” bring along?'],
  ],
  caches: [
    ['哪家工具最爱囤货？', 'Which tool has the biggest stash?'],
    ['为了下次快几秒，这次存了多少？', 'How much did we save on disk to save a few seconds next time?'],
    ['包管理器和编译器，谁存得多？', 'Who cached more, the package manager or the compiler?'],
  ],
  sessions: [
    ['哪个项目最占地方？', 'Which project takes the most space?'],
    ['编译结束了，产物还在吗？', 'The build finished. What is still on disk?'],
    ['项目里，依赖和构建产物谁更大？', 'Which takes more space, dependencies or builds?'],
  ],
  preview: [
    ['清理前，再看看谁还在用…', 'Checking what’s still in use…'],
    ['再过一遍，哪些能清？', 'Double-checking what can go…'],
    ['老清单，再核一次…', 'Rechecking the last cleanup list…'],
  ],
} as const;

export function loadingLine(view: keyof typeof lines, round: number, lang: 'zh' | 'en') {
  const choices = lines[view];
  return choices[round % choices.length][lang === 'zh' ? 0 : 1];
}

export function nextVisit(): number {
  const key = 'devreaper.loadingRound';
  try {
    const previous = Number(sessionStorage.getItem(key));
    const round = Number.isSafeInteger(previous) && previous >= 0 ? previous : 0;
    sessionStorage.setItem(key, String(round + 1));
    return round;
  } catch {
    // Embedded hosts can disable session storage.
    return Math.floor(Math.random() * 60);
  }
}
