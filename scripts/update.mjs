import { ensureSubmodules, plugins, prepareEnvironment, root, run } from './common.mjs'

try {
  prepareEnvironment({ build: false })
  ensureSubmodules()

  for (const plugin of plugins) {
    const status = run('git', ['status', '--porcelain'], { cwd: plugin.source, capture: true })
    if (status) {
      throw new Error(`${plugin.relative} has local changes. Commit, stash, or discard them before updating.`)
    }
  }

  for (const plugin of plugins) {
    console.log(`Fetching ${plugin.name}...`)
    run('git', ['fetch', 'origin', 'main'], { cwd: plugin.source })
  }

  for (const plugin of plugins) {
    const localMain = run('git', ['branch', '--list', 'main'], { cwd: plugin.source, capture: true })
    if (!localMain) run('git', ['branch', 'main', 'origin/main'], { cwd: plugin.source })
    run('git', ['checkout', 'main'], { cwd: plugin.source })
    run('git', ['merge', '--ff-only', 'origin/main'], { cwd: plugin.source })
    const commit = run('git', ['rev-parse', 'HEAD'], { cwd: plugin.source, capture: true })
    console.log(`${plugin.name}: ${commit}`)
  }

  console.log('Submodules are updated. Run npm run plugins:install to build and link these commits.')
  console.log('Review and commit the changed submodule pointers in openidea-plugins when you want to pin this combination.')
} catch (error) {
  console.error(`Plugin update failed: ${error.message}`)
  process.exitCode = 1
}
