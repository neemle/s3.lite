import { Injectable, signal } from '@angular/core';
import { Observable, filter, map, retry } from 'rxjs';
import { ConsoleLog, parseConsoleLog } from './console-log';

export const LOG_RECONNECT_DELAY_MS = 3000;
export const LOG_HEARTBEAT_MS = 10_000;

export type LogSocketStatus = 'closed' | 'connecting' | 'open';

/** `ws(s)://host/<base href>ws/console/?logType=&node=`; the dev proxy forwards `/ws`. */
export function consoleLogUrl(
  logType: string,
  node: string,
  baseUri: string = document.baseURI,
): string {
  const url = new URL('ws/console/', baseUri);
  url.protocol = url.protocol === 'https:' ? 'wss:' : 'ws:';
  url.searchParams.set('logType', logType);
  url.searchParams.set('node', node);
  return url.toString();
}

/**
 * RxJS wrapper over `/ws/console`. Each subscription owns one socket: it answers the
 * server with an "ok" heartbeat every 10 s and reconnects 3 s after the connection drops.
 * Unsubscribing closes the socket (code 1000) and stops the heartbeat.
 */
@Injectable({ providedIn: 'root' })
export class ConsoleLogSocket {
  private readonly statusState = signal<LogSocketStatus>('closed');
  readonly status = this.statusState.asReadonly();

  /** Live log entries of the node and log type. */
  stream(logType: string, node: string): Observable<ConsoleLog> {
    return this.frames(consoleLogUrl(logType, node)).pipe(
      map((frame) => parseConsoleLog(frame)),
      filter((log): log is ConsoleLog => log !== null),
    );
  }

  private frames(url: string): Observable<string> {
    return new Observable<string>((subscriber) => {
      this.statusState.set('connecting');
      const ws = new WebSocket(url);
      let heartbeat: ReturnType<typeof setInterval> | undefined;
      ws.onopen = () => {
        this.statusState.set('open');
        ws.send('ok');
        heartbeat = setInterval(() => ws.send('ok'), LOG_HEARTBEAT_MS);
      };
      ws.onmessage = (event: MessageEvent) =>
        subscriber.next(String(event.data));
      ws.onclose = () => {
        clearInterval(heartbeat);
        this.statusState.set('connecting');
        subscriber.error(new Error('console log socket closed'));
      };
      return () => {
        clearInterval(heartbeat);
        ws.onclose = null;
        ws.onmessage = null;
        ws.close(1000);
        this.statusState.set('closed');
      };
    }).pipe(retry({ delay: LOG_RECONNECT_DELAY_MS }));
  }
}
