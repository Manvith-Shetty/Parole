import { config } from './config'

export function liveOnly(what: string): string {
  if (config.treeConfigured) {
    return `Demo Mode is on, so nothing here talks to the agent runner. Turn Demo Mode off in the topbar to see ${what}.`
  }
  return `No Parole tree or agent runner is connected to this page, so there is nothing live to show for ${what}. The banner above says how to connect one.`
}
