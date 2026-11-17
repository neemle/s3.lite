import { Injectable, signal } from '@angular/core';
import {
  Observable,
  filter,
  finalize,
  map,
  retry,
  share,
  takeWhile,
  tap,
} from 'rxjs';
import {
  ObjectManagerError,
  ObjectManagerEvent,
  ObjectManagerRequest,
  ObjectManagerResponse,
} from './ws-messages';

export const RECONNECT_DELAY_MS = 3000;

export type SocketStatus = 'closed' | 'connecting' | 'open';

type Step = ObjectManagerEvent | 'end';

type ConnectionEvent =
  | { readonly type: 'open' }
  | { readonly type: 'message'; readonly response: ObjectManagerResponse };

/** `ws(s)://host/<base href>ws/objectManager`; the dev proxy forwards `/ws`. */
export function objectManagerUrl(baseUri: string = document.baseURI): string {
  const url = new URL('ws/objectManager', baseUri);
  url.protocol = url.protocol === 'https:' ? 'wss:' : 'ws:';
  return url.toString();
}

function parseResponse(raw: unknown): ObjectManagerResponse | null {
  try {
    return JSON.parse(String(raw)) as ObjectManagerResponse;
  } catch {
    return null;
  }
}

function toError(response: ObjectManagerResponse): ObjectManagerError {
  const error = response.error;
  return new ObjectManagerError(
    error?.Code ?? 0,
    error?.APIError.message || 'An error occurred',
    error?.APIError.detailedMessage || 'An unknown error occurred.',
  );
}

/**
 * RxJS wrapper over `/ws/objectManager`. One shared socket lives while at least one list
 * stream is subscribed; it reconnects after a delay when the connection drops, and every
 * stream replays its request on the new connection (announced with a `reset` event).
 */
@Injectable({ providedIn: 'root' })
export class ObjectManagerSocket {
  private readonly statusState = signal<SocketStatus>('closed');
  private socket: WebSocket | null = null;
  private lastRequestId = 0;

  readonly status = this.statusState.asReadonly();

  private readonly connection$ = new Observable<ConnectionEvent>(
    (subscriber) => {
      this.statusState.set('connecting');
      const ws = new WebSocket(objectManagerUrl());
      ws.onopen = () => {
        this.socket = ws;
        this.statusState.set('open');
        subscriber.next({ type: 'open' });
      };
      ws.onmessage = (event: MessageEvent) => {
        const response = parseResponse(event.data);
        if (response) {
          subscriber.next({ type: 'message', response });
        }
      };
      ws.onclose = () =>
        subscriber.error(new Error('objectManager socket closed'));
      return () => this.teardown(ws);
    },
  ).pipe(retry({ delay: RECONNECT_DELAY_MS }), share());

  /** Streams the listing of `prefix` (chunks, then completes on `request_end`). */
  list(bucket: string, prefix: string): Observable<ObjectManagerEvent> {
    const requestId = ++this.lastRequestId;
    let ended = false;
    return this.connection$.pipe(
      map((event) => this.handle(event, requestId, bucket, prefix)),
      filter((event): event is Step => event !== null),
      tap((event) => (ended ||= event === 'end')),
      takeWhile((event): event is ObjectManagerEvent => event !== 'end'),
      finalize(() => this.cancel(requestId, ended)),
    );
  }

  private handle(
    event: ConnectionEvent,
    requestId: number,
    bucket: string,
    prefix: string,
  ): Step | null {
    if (event.type === 'open') {
      this.send({
        mode: 'objects',
        request_id: requestId,
        bucket_name: bucket,
        prefix,
      });
      return { kind: 'reset' };
    }
    const response = event.response;
    if (response.request_id !== requestId) {
      return null;
    }
    if (response.error) {
      throw toError(response);
    }
    if (response.request_end) {
      return 'end';
    }
    return response.data ? { kind: 'items', items: response.data } : null;
  }

  private send(request: ObjectManagerRequest): void {
    if (this.socket?.readyState === WebSocket.OPEN) {
      this.socket.send(JSON.stringify(request));
    }
  }

  private cancel(requestId: number, ended: boolean): void {
    if (!ended) {
      this.send({ mode: 'cancel', request_id: requestId });
    }
  }

  private teardown(ws: WebSocket): void {
    ws.onclose = null;
    ws.onmessage = null;
    ws.close();
    if (this.socket === ws) {
      this.socket = null;
    }
    this.statusState.set('closed');
  }
}
