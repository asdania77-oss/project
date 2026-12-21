'use strict';

// A rejected task may be isolated. An uncaught exception can leave SDK state inconsistent.
module.exports = function installProcessErrors(proc, log, shutdown, exit) {
  let fatal = false;
  function report(stage, err) {
    try { log(stage, err); } catch { /* Reporting cannot throw from a process handler. */ }
  }
  proc.on('unhandledRejection', reason => report('process.unhandledRejection', reason));
  proc.on('uncaughtException', err => {
    report('process.uncaughtException', err);
    if (fatal) return;
    fatal = true;
    const watchdog = setTimeout(() => exit(1), 12000);
    watchdog.unref?.();
    try {
      Promise.resolve(shutdown()).catch(failure => {
        report('process.shutdown', failure);
        clearTimeout(watchdog);
        exit(1);
      });
    } catch (failure) {
      report('process.shutdown', failure);
      clearTimeout(watchdog);
      exit(1);
    }
  });
  return () => fatal;
};
