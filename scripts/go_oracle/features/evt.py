"""Event targets against real brokers (DOS-83), run inside the s3lite-feat-brk image (s3lite-oracle-py + broker client libs).
  evt.py conf    <ep> <kind>              buckets evb (versioned, all events) and evf (prefix/suffix filter) -> arn:minio:sqs::FEAT:<kind>
  evt.py ops     <ep>                     the operation set of events.py (put/copy/multipart/tagging/delete/...)
  evt.py sink    <kind> <host> <out.jsonl>  subscribe (nats/mqtt/amqp) and append every message as one JSON line until killed
  evt.py read    <kind> <host> <out.jsonl>  read the stored events (redis list, postgres/mysql table, kafka topic, elasticsearch index) once
  evt.py norm    <kind> <raw.jsonl> <out.json>  normalised, order independent record
Every kind uses id `feat`: nats subject evsubj, mqtt topic evtopic, kafka topic evtopic, nsq topic evtopic, redis key evlist (access format),
postgres/mysql table evtable (access format), amqp exchange evx (fanout)."""
import asyncio
import json
import sys
import time

sys.path.insert(0, "/py/features")
import events as ev  # noqa: E402
from fx import cl, dump  # noqa: E402

HOSTKIND = {"redis": "redis", "nats": "nats", "mqtt": "mosquitto", "nsq": "nsqd", "amqp": "rabbit", "postgres": "pg", "mysql": "my", "kafka": "kafka", "elasticsearch": "es"}


def conf(c, kind):
    ev.ARN = "arn:minio:sqs::FEAT:" + {"postgres": "postgresql"}.get(kind, kind)
    ev.conf(c)


def sink(kind, host, out):
    f = open(out, "a", buffering=1)

    def w(payload):
        if isinstance(payload, bytes):
            payload = payload.decode("utf-8", "replace")
        f.write(json.dumps({"raw": payload}) + "\n")

    if kind == "nats":
        import nats

        async def run():
            nc = await nats.connect("nats://%s:4222" % host)

            async def cb(m):
                w(m.data)

            await nc.subscribe("evsubj", cb=cb)
            while True:
                await asyncio.sleep(1)

        asyncio.run(run())
    elif kind == "mqtt":
        import paho.mqtt.client as mqtt

        c = mqtt.Client(mqtt.CallbackAPIVersion.VERSION2)
        c.on_message = lambda cl_, ud, m: w(m.payload)
        c.on_connect = lambda cl_, ud, fl, rc, pr=None: cl_.subscribe("evtopic", qos=1)
        c.connect(host, 1883)
        c.loop_forever()
    elif kind == "amqp":
        import pika

        conn = pika.BlockingConnection(pika.ConnectionParameters(host, credentials=pika.PlainCredentials("guest", "guest")))
        ch = conn.channel()
        ch.exchange_declare("evx", "fanout", durable=True)
        q = ch.queue_declare("evq", durable=True).method.queue
        ch.queue_bind(q, "evx", "")
        for m, props, body in ch.consume(q, auto_ack=True):
            w(body)


def read(kind, host, out):
    f = open(out, "w", buffering=1)

    def w(payload):
        if isinstance(payload, bytes):
            payload = payload.decode("utf-8", "replace")
        f.write(json.dumps({"raw": payload}) + "\n")

    if kind == "redis":
        import redis

        r = redis.Redis(host=host)
        for v in r.lrange("evlist", 0, -1):
            w(v)
    elif kind == "postgres":
        import psycopg2

        c = psycopg2.connect(host=host, user="postgres", password="pw", dbname="postgres")
        cur = c.cursor()
        cur.execute("select event_time, event_data from evtable order by event_time")
        for t, d in cur.fetchall():
            w(json.dumps(d) if not isinstance(d, str) else d)
    elif kind == "mysql":
        import pymysql

        c = pymysql.connect(host=host, user="root", password="pw", database="evdb")
        cur = c.cursor()
        cur.execute("select event_time, event_data from evtable order by event_time")
        for t, d in cur.fetchall():
            w(d)
    elif kind == "kafka":
        from kafka import KafkaConsumer

        cons = KafkaConsumer("evtopic", bootstrap_servers=host + ":9092", auto_offset_reset="earliest", consumer_timeout_ms=15000, group_id=None)
        for m in cons:
            f.write(json.dumps({"raw": m.value.decode("utf-8", "replace"), "key": m.key.decode() if m.key else None}) + "\n")
    elif kind == "elasticsearch":
        import requests

        requests.post("http://%s:9200/evindex/_refresh" % host, timeout=30)
        r = requests.get("http://%s:9200/evindex/_search" % host, params={"size": 10000}, timeout=60).json()
        for h in r.get("hits", {}).get("hits", []):
            w(json.dumps(h["_source"]))
    elif kind == "nsq":
        import urllib.request

        # nsq_tail output (one message per line) is produced by the shell; nothing to do here
        pass


def records_of(raw):
    """event records from one stored/delivered message in any of the target formats"""
    try:
        j = json.loads(raw) if isinstance(raw, str) else raw
    except Exception:
        return [("unparsable", raw)]
    if isinstance(j, str):
        try:
            j = json.loads(j)
        except Exception:
            pass
    out = []
    if isinstance(j, dict) and "Records" in j:  # webhook-like body: EventName, Key, Records
        out.append(("body", j))
    elif isinstance(j, dict) and "Event" in j:  # access format: {"Event":[record], "EventTime": ".."}
        out.append(("access", j))
    elif isinstance(j, list):
        for x in j:
            out.extend(records_of(x))
    else:
        out.append(("other", j))
    return out


def norm_rec(r):
    return ev.norm_event({"path": "", "auth": None, "ct": None, "body": {"Records": [r]}})["Records"][0]


def norm(kind, raw, out):
    evs = []
    for line in open(raw, encoding="utf-8"):
        m = json.loads(line)
        for shape, j in records_of(m["raw"]):
            if shape == "body":
                e = {"shape": "body", "top": sorted(j.keys()), "EventName": j.get("EventName"), "Key": j.get("Key"), "Records": [norm_rec(r) for r in j["Records"]]}
            elif shape == "access":
                t = j.get("EventTime", "")
                e = {"shape": "access", "top": sorted(j.keys()), "EventTime": "ok" if len(t) >= 19 else "BAD " + t, "Records": [norm_rec(r) for r in j["Event"]]}
            else:
                e = {"shape": shape, "value": j}
            if m.get("key") is not None:
                e["msgkey"] = m["key"]
            evs.append(e)
    evs.sort(key=lambda e: json.dumps(e, sort_keys=True))
    names = {}
    for e in evs:
        for r in e.get("Records", []):
            names[r.get("eventName")] = names.get(r.get("eventName"), 0) + 1
    dump(out, {"count": len(evs), "by_name": names, "events": evs})


if __name__ == "__main__":
    m = sys.argv[1]
    if m == "conf":
        conf(cl(sys.argv[2]), sys.argv[3])
    elif m == "ops":
        ev.ops(cl(sys.argv[2]))
    elif m == "sink":
        sink(sys.argv[2], sys.argv[3], sys.argv[4])
    elif m == "read":
        read(sys.argv[2], sys.argv[3], sys.argv[4])
    elif m == "norm":
        norm(sys.argv[2], sys.argv[3], sys.argv[4])
