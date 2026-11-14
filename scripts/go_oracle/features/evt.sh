# Event targets against real brokers (sourced by features_suite.sh):  features_suite.sh evt <kind>... | diff
#   kinds: redis nats mqtt nsq amqp postgres mysql kafka elasticsearch
# For every kind a broker container (s3lite-feat-brk) is started, the same target (id `feat`, configured through MINIO_NOTIFY_* env)
# is run on Go and on Rust with the event operation set of events.py and what the broker received / stored is compared
# (.check/feat_out/evt/<kind>.go.json vs <kind>.rust.json).
BRK=s3lite-feat-brk SNK=s3lite-feat-brk-sink EV=s3lite-feat-evt-v
mkdir -p $F

pyb() { docker run --rm -i -e PYTHONPATH=/py --network $NET -v "$(p scripts/go_oracle):/py:ro" -v "$(p .check):/chk" -w /py s3lite-feat-brk python -X utf8 "$@"; }
brk_image() {
  docker image inspect s3lite-feat-brk >/dev/null 2>&1 && return 0
  docker build -q -t s3lite-feat-brk - >/dev/null <<DF
FROM s3lite-oracle-py
RUN pip install --no-cache-dir redis paho-mqtt nats-py pika psycopg2-binary pymysql cryptography kafka-python
DF
}

# broker_up <kind>: start the broker and wait until it answers; sets TENV (server env args)
broker_up() {
  local kind="$1"; docker rm -f $BRK >/dev/null 2>&1
  local H=$BRK
  case $kind in
  redis)    docker run -d --name $BRK --network $NET redis:7-alpine >/dev/null
            TENV=(-e MINIO_NOTIFY_REDIS_ENABLE_FEAT=on -e MINIO_NOTIFY_REDIS_ADDRESS_FEAT=$H:6379 -e MINIO_NOTIFY_REDIS_KEY_FEAT=evlist -e MINIO_NOTIFY_REDIS_FORMAT_FEAT=access) ;;
  nats)     docker run -d --name $BRK --network $NET nats:2-alpine >/dev/null
            TENV=(-e MINIO_NOTIFY_NATS_ENABLE_FEAT=on -e MINIO_NOTIFY_NATS_ADDRESS_FEAT=$H:4222 -e MINIO_NOTIFY_NATS_SUBJECT_FEAT=evsubj) ;;
  mqtt)     docker run -d --name $BRK --network $NET eclipse-mosquitto:2 sh -c 'printf "listener 1883\nallow_anonymous true\n" > /tmp/m.conf; exec mosquitto -c /tmp/m.conf' >/dev/null
            TENV=(-e MINIO_NOTIFY_MQTT_ENABLE_FEAT=on -e MINIO_NOTIFY_MQTT_BROKER_FEAT=tcp://$H:1883 -e MINIO_NOTIFY_MQTT_TOPIC_FEAT=evtopic -e MINIO_NOTIFY_MQTT_QOS_FEAT=1) ;;
  nsq)      docker run -d --name $BRK --network $NET nsqio/nsq:v1.3.0 /nsqd >/dev/null
            TENV=(-e MINIO_NOTIFY_NSQ_ENABLE_FEAT=on -e MINIO_NOTIFY_NSQ_NSQD_ADDRESS_FEAT=$H:4150 -e MINIO_NOTIFY_NSQ_TOPIC_FEAT=evtopic) ;;
  amqp)     docker run -d --name $BRK --network $NET rabbitmq:3-alpine >/dev/null
            TENV=(-e MINIO_NOTIFY_AMQP_ENABLE_FEAT=on -e MINIO_NOTIFY_AMQP_URL_FEAT=amqp://guest:guest@$H:5672 -e MINIO_NOTIFY_AMQP_EXCHANGE_FEAT=evx
                  -e MINIO_NOTIFY_AMQP_EXCHANGE_TYPE_FEAT=fanout -e MINIO_NOTIFY_AMQP_DURABLE_FEAT=on -e MINIO_NOTIFY_AMQP_ROUTING_KEY_FEAT=evrk) ;;
  postgres) docker run -d --name $BRK --network $NET -e POSTGRES_PASSWORD=pw postgres:16-alpine >/dev/null
            TENV=(-e MINIO_NOTIFY_POSTGRES_ENABLE_FEAT=on -e "MINIO_NOTIFY_POSTGRES_CONNECTION_STRING_FEAT=host=$H port=5432 user=postgres password=pw dbname=postgres sslmode=disable"
                  -e MINIO_NOTIFY_POSTGRES_TABLE_FEAT=evtable -e MINIO_NOTIFY_POSTGRES_FORMAT_FEAT=access) ;;
  mysql)    docker run -d --name $BRK --network $NET -e MYSQL_ROOT_PASSWORD=pw -e MYSQL_DATABASE=evdb mysql:8.4 --mysql-native-password=ON >/dev/null
            TENV=(-e MINIO_NOTIFY_MYSQL_ENABLE_FEAT=on -e "MINIO_NOTIFY_MYSQL_DSN_STRING_FEAT=root:pw@tcp($H:3306)/evdb" -e MINIO_NOTIFY_MYSQL_TABLE_FEAT=evtable -e MINIO_NOTIFY_MYSQL_FORMAT_FEAT=access) ;;
  kafka)    docker run -d --name $BRK --network $NET -e KAFKA_NODE_ID=1 -e KAFKA_PROCESS_ROLES=broker,controller -e KAFKA_LISTENERS=PLAINTEXT://:9092,CONTROLLER://:9093\
                  -e KAFKA_ADVERTISED_LISTENERS=PLAINTEXT://$H:9092 -e KAFKA_CONTROLLER_LISTENER_NAMES=CONTROLLER -e KAFKA_LISTENER_SECURITY_PROTOCOL_MAP=CONTROLLER:PLAINTEXT,PLAINTEXT:PLAINTEXT\
                  -e KAFKA_CONTROLLER_QUORUM_VOTERS=1@localhost:9093 -e KAFKA_OFFSETS_TOPIC_REPLICATION_FACTOR=1 -e KAFKA_TRANSACTION_STATE_LOG_REPLICATION_FACTOR=1\
                  -e KAFKA_TRANSACTION_STATE_LOG_MIN_ISR=1 -e KAFKA_GROUP_INITIAL_REBALANCE_DELAY_MS=0 -e KAFKA_HEAP_OPTS="-Xmx512m -Xms256m" apache/kafka:3.9.0 >/dev/null
            TENV=(-e MINIO_NOTIFY_KAFKA_ENABLE_FEAT=on -e MINIO_NOTIFY_KAFKA_BROKERS_FEAT=$H:9092 -e MINIO_NOTIFY_KAFKA_TOPIC_FEAT=evtopic) ;;
  elasticsearch) docker run -d --name $BRK --network $NET -e discovery.type=single-node -e xpack.security.enabled=false -e "ES_JAVA_OPTS=-Xms512m -Xmx512m" docker.elastic.co/elasticsearch/elasticsearch:7.17.24 >/dev/null
            TENV=(-e MINIO_NOTIFY_ELASTICSEARCH_ENABLE_FEAT=on -e MINIO_NOTIFY_ELASTICSEARCH_URL_FEAT=http://$H:9200 -e MINIO_NOTIFY_ELASTICSEARCH_INDEX_FEAT=evindex -e MINIO_NOTIFY_ELASTICSEARCH_FORMAT_FEAT=access) ;;
  *) echo "unknown kind $kind"; return 2 ;;
  esac
  # readiness
  local i ok=1
  for ((i = 0; i < 90; i++)); do
    case $kind in
    redis)    docker exec $BRK redis-cli ping 2>/dev/null | grep -q PONG && ok=0 ;;
    nats)     docker run --rm --network $NET alpine sh -c "nc -z $H 4222" 2>/dev/null && ok=0 ;;
    mqtt)     docker run --rm --network $NET alpine sh -c "nc -z $H 1883" 2>/dev/null && ok=0 ;;
    nsq)      docker run --rm --network $NET alpine sh -c "nc -z $H 4150" 2>/dev/null && ok=0 ;;
    amqp)     docker exec -u rabbitmq $BRK rabbitmq-diagnostics -q check_port_connectivity >/dev/null 2>&1 && docker run --rm --network $NET alpine sh -c "nc -z $H 5672" 2>/dev/null && ok=0 ;;
    postgres) docker exec $BRK pg_isready -U postgres 2>/dev/null | grep -q accepting && ok=0 ;;
    mysql)    docker exec $BRK mysqladmin -uroot -ppw ping 2>/dev/null | grep -q alive && ok=0 ;;
    elasticsearch) docker exec $BRK curl -s -o /dev/null -w "%{http_code}" http://localhost:9200 2>/dev/null | grep -q 200 && ok=0 ;;
    kafka)    docker exec $BRK /opt/kafka/bin/kafka-topics.sh --bootstrap-server localhost:9092 --list >/dev/null 2>&1 && ok=0 ;;
    esac
    [ $ok = 0 ] && break; sleep 2
  done
  [ $ok = 0 ] || { echo "broker $kind not ready"; docker logs --tail 20 $BRK; return 1; }
  [ $kind = postgres -o $kind = mysql ] && sleep 3
  return 0
}

evt_run() { # evt_run <kind> <go|rust>
  local kind="$1" runner="$2" lab="$1.$2"
  newvol $EV
  broker_up $kind || { rmvols $EV; return 1; }
  docker rm -f $SNK >/dev/null 2>&1; rm -f $F/raw.$lab.jsonl
  case $kind in nats|mqtt|amqp)
    docker run -d --name $SNK --network $NET -e PYTHONPATH=/py -v "$(p scripts/go_oracle):/py:ro" -v "$(p .check):/chk" s3lite-feat-brk python -u /py/features/evt.py sink $kind $BRK /chk/feat_out/evt/raw.$lab.jsonl >/dev/null
    sleep 4 ;;
  esac
  srv $runner s3lite-feat-evt $EV "${TENV[@]}" || { docker logs --tail 30 $BRK; rmvols $EV; return 1; }
  pyb features/evt.py conf http://s3lite-feat-evt:9000 $kind > $F/$lab.conf.txt 2>&1; tail -3 $F/$lab.conf.txt
  pyb features/evt.py ops http://s3lite-feat-evt:9000 > $F/$lab.ops.txt 2>&1
  sleep 8
  case $kind in
  nsq) docker run --rm --network $NET nsqio/nsq:v1.3.0 sh -c "timeout 25 /nsq_tail --nsqd-tcp-address=$BRK:4150 --topic=evtopic --channel=c$$ --n=100000 || true" 2>/dev/null \
         | python3 -c 'import sys,json
for l in sys.stdin:
    l=l.strip()
    if l.startswith("{") or l.startswith("["): print(json.dumps({"raw": l}))' > $F/raw.$lab.jsonl ;;
  redis|postgres|mysql|kafka|elasticsearch) pyb features/evt.py read $kind $BRK /chk/feat_out/evt/raw.$lab.jsonl > $F/$lab.read.txt 2>&1; tail -3 $F/$lab.read.txt ;;
  esac
  docker rm -f $SNK >/dev/null 2>&1
  stop s3lite-feat-evt evt_$lab
  grep -i "error\|fail\|panic" $OUT/logs/evt_$lab.log | sort | uniq -c | sort -rn | head -5
  [ -f $F/raw.$lab.jsonl ] || : > $F/raw.$lab.jsonl
  pyb features/evt.py norm $kind /chk/feat_out/evt/raw.$lab.jsonl /chk/feat_out/evt/$lab.json
  python3 -c "import json;d=json.load(open('$F/$lab.json'));print('$lab events:',d['count'],d['by_name'])"
  docker rm -f $BRK >/dev/null 2>&1; rmvols $EV
}

brk_image
for ph in $PHASES; do
  case $ph in
  diff) for k in redis nats mqtt nsq amqp postgres mysql kafka elasticsearch; do [ -f $F/$k.go.json ] && [ -f $F/$k.rust.json ] && { echo "== $k"; diffrec evt $k.go $k.rust; }; done ;;
  *) evt_run $ph go; evt_run $ph rust; diffrec evt $ph.go $ph.rust ;;
  esac
done
