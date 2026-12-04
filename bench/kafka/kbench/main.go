// A throwaway load client: makes a topic, produces N records of SIZE bytes, or reads them back, and prints the rate.
package main

import (
	"context"
	"crypto/rand"
	"flag"
	"fmt"
	"os"
	"sort"
	"sync"
	"time"

	"github.com/twmb/franz-go/pkg/kadm"
	"github.com/twmb/franz-go/pkg/kgo"
)

func main() {
	brokers := flag.String("brokers", "127.0.0.1:9092", "")
	topic := flag.String("topic", "bench", "")
	n := flag.Int("n", 200000, "records")
	size := flag.Int("size", 1000, "value bytes")
	parts := flag.Int("parts", 3, "partitions")
	acks := flag.String("acks", "1", "1 or all")
	mode := flag.String("mode", "produce", "create, produce or consume")
	first := flag.Int("first", 1041, "app: the first order number; dups: count only orders from it on")
	idem := flag.Bool("idem", false, "app: idempotent writes on (enable.idempotence), as the Lab's lesson says")
	flag.Parse()
	ctx := context.Background()

	switch *mode {
	case "create":
		cl, err := kgo.NewClient(kgo.SeedBrokers(*brokers))
		must(err)
		adm := kadm.NewClient(cl)
		res, err := adm.CreateTopics(ctx, int32(*parts), 1, nil, *topic)
		must(err)
		for _, r := range res {
			must(r.Err)
		}
		cl.Close()
		fmt.Println("created", *topic)
	case "produce":
		opts := []kgo.Opt{kgo.SeedBrokers(*brokers), kgo.DefaultProduceTopic(*topic), kgo.ProducerLinger(5 * time.Millisecond), kgo.ProducerBatchCompression(kgo.NoCompression())}
		if *acks == "1" {
			opts = append(opts, kgo.RequiredAcks(kgo.LeaderAck()), kgo.DisableIdempotentWrite())
		}
		cl, err := kgo.NewClient(opts...)
		must(err)
		// Every record its own random bytes, made before the clock starts, so nothing compresses or repeats.
		pool := make([]byte, *n**size)
		_, _ = rand.Read(pool)
		var wg sync.WaitGroup
		var failed error
		var mu sync.Mutex
		start := time.Now()
		for i := 0; i < *n; i++ {
			wg.Add(1)
			cl.Produce(ctx, &kgo.Record{Value: pool[i**size : (i+1)**size]},func(_ *kgo.Record, err error) {
				if err != nil {
					mu.Lock()
					failed = err
					mu.Unlock()
				}
				wg.Done()
			})
		}
		wg.Wait()
		took := time.Since(start)
		must(failed)
		cl.Close()
		report("produce acks="+*acks, *n, *size, took)
	case "steady":
		// A developer's app: RATE records/s, acks as given, for N seconds, and a consumer group (auto-commit, 5 s) reading them.
		rate := *size // reuse -size as the rate
		popts := []kgo.Opt{kgo.SeedBrokers(*brokers), kgo.DefaultProduceTopic(*topic)}
		if *acks == "1" {
			popts = append(popts, kgo.RequiredAcks(kgo.LeaderAck()), kgo.DisableIdempotentWrite())
		}
		p, err := kgo.NewClient(popts...)
		must(err)
		c, err := kgo.NewClient(kgo.SeedBrokers(*brokers), kgo.ConsumeTopics(*topic), kgo.ConsumerGroup("steady"))
		must(err)
		cctx, stop := context.WithCancel(ctx)
		read := 0
		go func() {
			for cctx.Err() == nil {
				fs := c.PollFetches(cctx)
				read += fs.NumRecords()
			}
		}()
		tick := time.NewTicker(time.Second / time.Duration(rate))
		end := time.After(time.Duration(*n) * time.Second)
		sent := 0
	loop:
		for {
			select {
			case <-tick.C:
				p.Produce(ctx, &kgo.Record{Value: []byte(fmt.Sprintf(`{"order":%d,"item":"tea","qty":2}`, sent))}, nil)
				sent++
			case <-end:
				break loop
			}
		}
		p.Flush(ctx)
		stop()
		c.Close()
		p.Close()
		fmt.Printf("steady: sent %d, read %d\n", sent, read)
	case "e2e":
		// A record's trip from produce to consume: N records, -size per second, each carrying its send time; a consumer
		// reading the topic from its end reports how long each took to arrive.
		rate := *size
		c, err := kgo.NewClient(kgo.SeedBrokers(*brokers), kgo.ConsumeTopics(*topic), kgo.ConsumeResetOffset(kgo.NewOffset().AtEnd()), kgo.FetchMaxWait(500*time.Millisecond))
		must(err)
		// Wait for the consumer to have its partitions before producing.
		for i := 0; i < 50; i++ {
			pctx, cancel := context.WithTimeout(ctx, 100*time.Millisecond)
			c.PollFetches(pctx)
			cancel()
		}
		popts := []kgo.Opt{kgo.SeedBrokers(*brokers), kgo.DefaultProduceTopic(*topic), kgo.ProducerLinger(0)}
		if *acks == "1" {
			popts = append(popts, kgo.RequiredAcks(kgo.LeaderAck()), kgo.DisableIdempotentWrite())
		}
		p, err := kgo.NewClient(popts...)
		must(err)
		took := make([]time.Duration, 0, *n)
		done := make(chan struct{})
		go func() {
			for len(took) < *n {
				fs := c.PollFetches(ctx)
				now := time.Now()
				fs.EachRecord(func(r *kgo.Record) {
					var sent int64
					fmt.Sscan(string(r.Value), &sent)
					took = append(took, now.Sub(time.Unix(0, sent)))
				})
			}
			close(done)
		}()
		tick := time.NewTicker(time.Second / time.Duration(rate))
		for i := 0; i < *n; i++ {
			<-tick.C
			p.Produce(ctx, &kgo.Record{Value: []byte(fmt.Sprint(time.Now().UnixNano()))}, nil)
		}
		select {
		case <-done:
		case <-time.After(30 * time.Second):
		}
		p.Close()
		c.Close()
		sort.Slice(took, func(a, b int) bool { return took[a] < took[b] })
		at := func(q float64) time.Duration { return took[int(q*float64(len(took)-1))] }
		fmt.Printf("e2e acks=%s: %d records, p50 %v p99 %v max %v\n", *acks, len(took), at(0.5), at(0.99), took[len(took)-1])
	case "larder":
		// A shop's traffic for the console's pictures, for -n seconds: users sign up, orders are placed, the payments
		// group answers each order on payments.settled or payments.failed, notifications reads all three, and one extra
		// notifications member comes and goes so the group's story has rebalances in it.
		end := time.Now().Add(time.Duration(*n) * time.Second)
		adm, err := kgo.NewClient(kgo.SeedBrokers(*brokers))
		must(err)
		_, _ = kadm.NewClient(adm).CreateTopics(ctx, 3, 1, nil, "users.signed-up", "orders.placed", "payments.settled", "payments.failed")
		adm.Close()
		p, err := kgo.NewClient(kgo.SeedBrokers(*brokers), kgo.ClientID("orders"))
		must(err)
		skus := []string{"tea-earl-grey", "oat-milk-1l", "sourdough", "olive-oil-500ml", "coffee-beans", "dark-chocolate", "honey-340g", "pasta-fusilli"}
		names := []string{"ada", "grace", "linus", "barbara", "ken", "margaret", "dennis", "frances"}
		pick := func(xs []string) string { b := make([]byte, 1); _, _ = rand.Read(b); return xs[int(b[0])%len(xs)] }
		id := func(prefix string) string { b := make([]byte, 5); _, _ = rand.Read(b); return fmt.Sprintf("%s_%x", prefix, b) }
		go func() {
			for time.Now().Before(end) {
				user := pick(names)
				if b := make([]byte, 1); true {
					_, _ = rand.Read(b)
					if b[0] < 40 {
						p.Produce(ctx, &kgo.Record{Topic: "users.signed-up", Key: []byte(user), Value: []byte(fmt.Sprintf(`{"user_id":"%s","name":"%s","plan":"basket","signed_up_at":"%s"}`, id("usr"), user, time.Now().UTC().Format(time.RFC3339)))}, nil)
					}
				}
				order := id("ord")
				p.Produce(ctx, &kgo.Record{Topic: "orders.placed", Key: []byte(order), Value: []byte(fmt.Sprintf(`{"order_id":"%s","customer":"%s","items":[{"sku":"%s","qty":2},{"sku":"%s","qty":1}],"total":"%d.%02d","currency":"GBP","placed_at":"%s"}`, order, user, pick(skus), pick(skus), 8+len(user), len(order)%100, time.Now().UTC().Format(time.RFC3339)))}, nil)
				time.Sleep(700 * time.Millisecond)
			}
		}()
		member := func(group, client string, topics ...string) *kgo.Client {
			c, err := kgo.NewClient(kgo.SeedBrokers(*brokers), kgo.ClientID(client), kgo.ConsumerGroup(group), kgo.ConsumeTopics(topics...), kgo.ConsumeResetOffset(kgo.NewOffset().AtStart()))
			must(err)
			return c
		}
		pay := member("payments", "payments", "orders.placed")
		go func() {
			for time.Now().Before(end) {
				fs := pay.PollFetches(ctx)
				fs.EachRecord(func(r *kgo.Record) {
					b := make([]byte, 1)
					_, _ = rand.Read(b)
					topic, status := "payments.settled", "settled"
					if b[0] < 30 {
						topic, status = "payments.failed", "card_declined"
					}
					p.Produce(ctx, &kgo.Record{Topic: topic, Key: r.Key, Value: []byte(fmt.Sprintf(`{"order_id":"%s","status":"%s","processor":"stripe-test"}`, r.Key, status))}, nil)
				})
			}
		}()
		read := func(c *kgo.Client) {
			for time.Now().Before(end) {
				c.PollFetches(ctx)
			}
		}
		go read(member("notifications", "notifications", "users.signed-up", "payments.settled", "payments.failed"))
		go read(member("fulfilment", "fulfilment", "payments.settled"))
		go func() {
			for time.Now().Before(end) {
				extra := member("notifications", "notifications-2", "users.signed-up", "payments.settled", "payments.failed")
				stop := time.Now().Add(25 * time.Second)
				for time.Now().Before(stop) && time.Now().Before(end) {
					pctx, cancel := context.WithTimeout(ctx, time.Second)
					extra.PollFetches(pctx)
					cancel()
				}
				extra.Close()
				time.Sleep(20 * time.Second)
			}
		}()
		time.Sleep(time.Until(end))
		p.Flush(ctx)
		fmt.Println("larder traffic done")
	case "group":
		// A new consumer group's first record: from the client starting to the first record in hand (join, sync, offsets,
		// fetch), on a topic that already holds records. Repeated N times with a new group each time.
		took := make([]time.Duration, 0, *n)
		for i := 0; i < *n; i++ {
			start := time.Now()
			c, err := kgo.NewClient(kgo.SeedBrokers(*brokers), kgo.ConsumeTopics(*topic), kgo.ConsumerGroup(fmt.Sprintf("first-%d-%d", time.Now().UnixNano(), i)), kgo.ConsumeResetOffset(kgo.NewOffset().AtStart()))
			must(err)
			for {
				fs := c.PollFetches(ctx)
				if fs.NumRecords() > 0 {
					break
				}
			}
			took = append(took, time.Since(start))
			c.Close()
		}
		sort.Slice(took, func(a, b int) bool { return took[a] < took[b] })
		fmt.Printf("group first record: %d groups, p50 %v max %v\n", len(took), took[len(took)/2], took[len(took)-1])
	case "topics":
		// N topics of -parts partitions each, made in one request, and how long that took.
		cl, err := kgo.NewClient(kgo.SeedBrokers(*brokers))
		must(err)
		adm := kadm.NewClient(cl)
		names := make([]string, *n)
		for i := range names {
			names[i] = fmt.Sprintf("%s-%04d", *topic, i)
		}
		start := time.Now()
		res, err := adm.CreateTopics(ctx, int32(*parts), 1, nil, names...)
		must(err)
		for _, r := range res {
			must(r.Err)
		}
		fmt.Printf("topics: %d x %d partitions in %v\n", *n, *parts, time.Since(start))
		cl.Close()
	case "latency":
		// N records, one at a time, each waited for (acks as given): how long an acknowledged write takes.
		opts := []kgo.Opt{kgo.SeedBrokers(*brokers), kgo.DefaultProduceTopic(*topic), kgo.ProducerLinger(0)}
		if *acks == "1" {
			opts = append(opts, kgo.RequiredAcks(kgo.LeaderAck()), kgo.DisableIdempotentWrite())
		}
		cl, err := kgo.NewClient(opts...)
		must(err)
		value := make([]byte, *size)
		_, _ = rand.Read(value)
		// Warm the connection and the partition.
		must(cl.ProduceSync(ctx, &kgo.Record{Value: value}).FirstErr())
		took := make([]time.Duration, 0, *n)
		for i := 0; i < *n; i++ {
			start := time.Now()
			must(cl.ProduceSync(ctx, &kgo.Record{Value: value}).FirstErr())
			took = append(took, time.Since(start))
		}
		cl.Close()
		sort.Slice(took, func(a, b int) bool { return took[a] < took[b] })
		at := func(q float64) time.Duration { return took[int(q*float64(len(took)-1))] }
		fmt.Printf("latency acks=%s: %d records, p50 %v p99 %v max %v\n", *acks, *n, at(0.5), at(0.99), took[len(took)-1])
	case "consume":
		cl, err := kgo.NewClient(kgo.SeedBrokers(*brokers), kgo.ConsumeTopics(*topic), kgo.ConsumeResetOffset(kgo.NewOffset().AtStart()))
		must(err)
		got := 0
		start := time.Now()
		for got < *n {
			fs := cl.PollFetches(ctx)
			fs.EachError(func(_ string, _ int32, err error) { must(err) })
			got += fs.NumRecords()
		}
		took := time.Since(start)
		cl.Close()
		report("consume", got, *size, took)
	case "app":
		// An orders service, written the way many are: each order is sent and waited for with a 2 s budget, and a send that
		// fails is retried, up to three tries. Idempotent writes are off (librdkafka's default, and many older Java
		// configs). It runs for -n seconds, one order every 400 ms, and prints what happened to each.
		opts := []kgo.Opt{kgo.SeedBrokers(*brokers), kgo.ClientID("orders-service"), kgo.DefaultProduceTopic(*topic), kgo.ProducerLinger(0)}
		if !*idem {
			opts = append(opts, kgo.DisableIdempotentWrite())
		}
		cl, err := kgo.NewClient(opts...)
		must(err)
		end := time.Now().Add(time.Duration(*n) * time.Second)
		id, acked, gaveUp, retried := *first, 0, 0, 0
		for time.Now().Before(end) {
			next := time.Now().Add(400 * time.Millisecond)
			rec := func() *kgo.Record {
				return &kgo.Record{Key: []byte(fmt.Sprintf("ord_%d", id)), Value: []byte(fmt.Sprintf(`{"order_id":"ord_%d","total":"18.40"}`, id))}
			}
			ok := false
			for try := 1; try <= 3 && !ok; try++ {
				sctx, cancel := context.WithTimeout(ctx, 2*time.Second)
				t0 := time.Now()
				err := cl.ProduceSync(sctx, rec()).FirstErr()
				cancel()
				took := time.Since(t0)
				switch {
				case err == nil && try == 1:
					fmt.Printf("order %d  acked in %.1f ms\n", id, float64(took.Microseconds())/1000)
					ok = true
				case err == nil:
					fmt.Printf("order %d  acked in %.1f ms, on try %d\n", id, float64(took.Microseconds())/1000, try)
					ok = true
				default:
					fmt.Printf("order %d  failed after %.1f s (%v): retrying\n", id, took.Seconds(), err)
					retried++
				}
			}
			if ok {
				acked++
			} else {
				fmt.Printf("order %d  gave up after 3 tries\n", id)
				gaveUp++
			}
			id++
			time.Sleep(time.Until(next))
		}
		cl.Close()
		fmt.Printf("orders: %d acked, %d given up, %d retries\n", acked, gaveUp, retried)
	case "dups":
		// Every record on the topic, by key: how many orders are there, and which were written more than once?
		cl, err := kgo.NewClient(kgo.SeedBrokers(*brokers), kgo.ConsumeTopics(*topic), kgo.ConsumeResetOffset(kgo.NewOffset().AtStart()))
		must(err)
		seen := map[string]int{}
		for {
			pctx, cancel := context.WithTimeout(ctx, time.Second)
			fs := cl.PollFetches(pctx)
			cancel()
			if fs.NumRecords() == 0 && pctx.Err() != nil {
				break
			}
			fs.EachRecord(func(r *kgo.Record) {
				var n int
				if _, err := fmt.Sscanf(string(r.Key), "ord_%d", &n); err == nil && n >= *first {
					seen[string(r.Key)]++
				}
			})
		}
		cl.Close()
		var twice []string
		total := 0
		for k, c := range seen {
			total += c
			if c > 1 {
				twice = append(twice, fmt.Sprintf("%s ×%d", k, c))
			}
		}
		sort.Strings(twice)
		fmt.Printf("%d records for %d orders on %s\n", total, len(seen), *topic)
		for _, d := range twice {
			fmt.Println("written more than once:", d)
		}
	case "count":
		// Every record on the topic, from the start, until a second goes by with nothing new: how many are there?
		cl, err := kgo.NewClient(kgo.SeedBrokers(*brokers), kgo.ConsumeTopics(*topic), kgo.ConsumeResetOffset(kgo.NewOffset().AtStart()))
		must(err)
		got := 0
		for {
			pctx, cancel := context.WithTimeout(ctx, time.Second)
			fs := cl.PollFetches(pctx)
			cancel()
			fs.EachError(func(_ string, _ int32, err error) {
				if err != context.DeadlineExceeded {
					must(err)
				}
			})
			if fs.NumRecords() == 0 && pctx.Err() != nil {
				break
			}
			got += fs.NumRecords()
		}
		cl.Close()
		fmt.Printf("%d records on %s\n", got, *topic)
	}
}

func report(what string, n, size int, took time.Duration) {
	s := took.Seconds()
	fmt.Printf("%s: %d records in %.2f s = %.0f records/s, %.0f MB/s\n", what, n, s, float64(n)/s, float64(n*size)/s/1e6)
}

func must(err error) {
	if err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
}
