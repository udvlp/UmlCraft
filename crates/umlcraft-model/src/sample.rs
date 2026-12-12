//! A small example project with a diagram of each UML kind but composite structures (class,
//! use case, sequence, activity, state machine, component, deployment) and a SysML requirement
//! diagram; no ER diagram and no structogram.
//! Used by tests and the format round trip; the app's sample project is its own
//! (`umlcraft-mcp/src/sample.rs`).

use crate::crud::{Crud, CrudAccessProps, CrudGroup, CrudMatrixProps};
use crate::diagram::{Color, DiagramKind, Presentation, Shape};
use crate::document::Document;
use crate::element::{
    ActivityEdgeProps, ActivityNodeKind, Aggregation, AssociationProps, ClassifierProps,
    CombinedFragmentProps, DiagramProps, DirectedProps, ElementData, ElementKind, InstanceKind,
    InstanceProps, InteractionOperandProps, InteractionOperator, LifelineProps, LinkEnd, LinkProps,
    MessageProps, MessageSort, Multiplicity, PseudostateKind, RequirementProps,
    RequirementRelation, SlotProps, StateProps, TestCaseProps, TransitionProps, TypeRef,
    Visibility,
};
use crate::geometry::{Point, Rect};
use crate::id::Id;
use crate::model::Model;
use crate::trace::TraceabilityProps;

/// Ids of the interesting elements in [`order_system`].
#[derive(Clone, Copy, Debug)]
pub struct OrderSystem {
    pub domain: Id,
    pub customer: Id,
    pub order: Id,
    pub order_customer: Id,
    pub premium: Id,
    pub premium_generalization: Id,
    pub class_diagram: Id,
    pub use_case_diagram: Id,
    pub sequence_diagram: Id,
    pub customer_lifeline: Id,
    pub activity_diagram: Id,
    pub state_diagram: Id,
    pub component_diagram: Id,
    pub deployment_diagram: Id,
    /// A class diagram showing objects and a link.
    pub object_diagram: Id,
    /// Requirements, a test case and the order satisfying one of them.
    pub requirement_diagram: Id,
}

pub fn order_system() -> (Document, OrderSystem) {
    let mut doc = Document::new(Model::new("Order System"));
    let root = doc.model().root();
    let ids = doc
        .edit("Create sample", |tx| {
            let domain = tx.create(root, ElementData::new("domain", ElementKind::Package))?;

            let customer = tx.create(domain, ElementData::new("Customer", ElementKind::class()))?;
            tx.create(
                customer,
                ElementData::new(
                    "name",
                    ElementKind::attribute(Some(TypeRef::Text("String".into()))),
                )
                .with_visibility(Visibility::Private),
            )?;
            let order = tx.create(domain, ElementData::new("Order", ElementKind::class()))?;
            tx.create(
                order,
                ElementData::new(
                    "total",
                    ElementKind::attribute(Some(TypeRef::Text("Money".into()))),
                )
                .with_visibility(Visibility::Private),
            )?;
            tx.create(order, ElementData::new("submit", ElementKind::operation(None)))?;
            let premium =
                tx.create(domain, ElementData::new("PremiumCustomer", ElementKind::class()))?;

            let mut association = AssociationProps::new(order, customer);
            association.ends[0].multiplicity = Some(Multiplicity::MANY);
            association.ends[1].multiplicity = Some(Multiplicity::ONE);
            association.ends[1].role = "customer".into();
            association.ends[0].aggregation = Aggregation::None;
            let order_customer =
                tx.create(domain, ElementData::new("", ElementKind::Association(association)))?;
            let premium_generalization = tx.create(
                domain,
                ElementData::new("", ElementKind::generalization(premium, customer)),
            )?;

            let class_diagram = tx.create(
                domain,
                ElementData::new("Domain", ElementKind::diagram(DiagramKind::Class)),
            )?;
            let n_customer =
                tx.add_node(class_diagram, Some(customer), Rect::new(80.0, 80.0, 160.0, 90.0))?;
            let n_order =
                tx.add_node(class_diagram, Some(order), Rect::new(380.0, 80.0, 160.0, 100.0))?;
            let n_premium =
                tx.add_node(class_diagram, Some(premium), Rect::new(80.0, 260.0, 160.0, 60.0))?;
            tx.add_edge(class_diagram, Some(order_customer), n_order, n_customer, vec![])?;
            tx.add_edge(
                class_diagram,
                Some(premium_generalization),
                n_premium,
                n_customer,
                vec![],
            )?;

            let actor = tx.create(root, ElementData::new("Clerk", ElementKind::actor()))?;
            let place_order =
                tx.create(root, ElementData::new("Place order", ElementKind::use_case()))?;
            let actor_link = tx
                .create(root, ElementData::new("", ElementKind::association(actor, place_order)))?;
            let use_case_diagram = tx.create(
                root,
                ElementData::new("Use cases", ElementKind::diagram(DiagramKind::UseCase)),
            )?;
            let n_actor =
                tx.add_node(use_case_diagram, Some(actor), Rect::new(60.0, 100.0, 40.0, 80.0))?;
            let n_uc = tx.add_node(
                use_case_diagram,
                Some(place_order),
                Rect::new(220.0, 110.0, 140.0, 60.0),
            )?;
            tx.add_edge(use_case_diagram, Some(actor_link), n_actor, n_uc, vec![])?;

            let interaction =
                tx.create(place_order, ElementData::new("Place order", ElementKind::Interaction))?;
            let customer_lifeline = tx.create(
                interaction,
                ElementData::new(
                    "c",
                    ElementKind::Lifeline(LifelineProps {
                        represents: Some(customer),
                        ..Default::default()
                    }),
                ),
            )?;
            let order_lifeline = tx.create(
                interaction,
                ElementData::new(
                    "o",
                    ElementKind::Lifeline(LifelineProps {
                        represents: Some(order),
                        ..Default::default()
                    }),
                ),
            )?;
            // The diagram comes first: what it does not show stays before what it shows.
            let sequence_diagram = tx.create(
                interaction,
                ElementData::new("Place order", ElementKind::diagram(DiagramKind::Sequence)),
            )?;
            // Messages and fragments in the order they happen.
            let items = tx.create(
                interaction,
                ElementData::new(
                    "",
                    ElementKind::CombinedFragment(CombinedFragmentProps {
                        operator: InteractionOperator::Loop,
                        covered: Vec::new(),
                    }),
                ),
            )?;
            let each_item = tx.create(
                items,
                ElementData::new(
                    "",
                    ElementKind::InteractionOperand(InteractionOperandProps {
                        guard: "more items".into(),
                    }),
                ),
            )?;
            let add_item = tx.create(
                each_item,
                ElementData::new(
                    "addItem",
                    ElementKind::Message(MessageProps {
                        arguments: "item".into(),
                        ..MessageProps::new(
                            MessageSort::Synchronous,
                            customer_lifeline,
                            order_lifeline,
                        )
                    }),
                ),
            )?;
            let submit = tx.create(
                interaction,
                ElementData::new(
                    "submit",
                    ElementKind::message(
                        MessageSort::Synchronous,
                        customer_lifeline,
                        order_lifeline,
                    ),
                ),
            )?;
            let confirmation = tx.create(
                interaction,
                ElementData::new(
                    "",
                    ElementKind::Message(MessageProps {
                        return_value: "confirmation".into(),
                        ..MessageProps::new(MessageSort::Reply, order_lifeline, customer_lifeline)
                    }),
                ),
            )?;
            // Laid out as Astah would: the frame, lifeline heads 110 × 30, the loop around the
            // first call, bars of 25 for the calls, the reply at the end of the second one. Each
            // call has its own bar on the customer too: a bar started inside the loop ends there.
            let d = sequence_diagram;
            tx.add_node(d, Some(d), Rect::new(35.0, 5.0, 360.0, 330.0))?;
            tx.add_presentation(
                d,
                Presentation::fragment(items, Rect::new(50.0, 120.0, 330.0, 70.0)),
            )?;
            let n_customer = tx.add_presentation(
                d,
                Presentation::lifeline(
                    customer_lifeline,
                    Rect::new(60.0, 50.0, 110.0, 30.0),
                    240.0,
                ),
            )?;
            let n_order = tx.add_presentation(
                d,
                Presentation::lifeline(order_lifeline, Rect::new(260.0, 50.0, 110.0, 30.0), 240.0),
            )?;
            tx.add_presentation(d, Presentation::activation(n_customer, 150.0, 25.0))?;
            tx.add_presentation(d, Presentation::activation(n_customer, 220.0, 45.0))?;
            tx.add_presentation(d, Presentation::activation(n_order, 150.0, 25.0))?;
            tx.add_presentation(d, Presentation::activation(n_order, 220.0, 25.0))?;
            for (message, from, to, y) in [
                (add_item, n_customer, n_order, 150.0),
                (submit, n_customer, n_order, 220.0),
                (confirmation, n_order, n_customer, 245.0),
            ] {
                tx.add_presentation(d, Presentation::message(message, from, to, y))?;
            }

            // The activity: the clerk checks the stock, the warehouse ships or the clerk cancels.
            let activity =
                tx.create(place_order, ElementData::new("Handle order", ElementKind::Activity))?;
            let activity_diagram = tx.create(
                activity,
                ElementData::new("Handle order", ElementKind::diagram(DiagramKind::Activity)),
            )?;
            let node = ElementKind::activity_node;
            let mut nodes = Vec::new();
            for (name, kind, (x, y, w, h)) in [
                ("Clerk", ElementKind::Partition, (40.0, 40.0, 220.0, 420.0)),
                ("Warehouse", ElementKind::Partition, (260.0, 40.0, 220.0, 420.0)),
                ("", node(ActivityNodeKind::Initial), (140.0, 100.0, 20.0, 20.0)),
                ("Check stock", node(ActivityNodeKind::Action), (90.0, 150.0, 120.0, 36.0)),
                ("", node(ActivityNodeKind::Decision), (138.0, 226.0, 24.0, 24.0)),
                ("Ship order", node(ActivityNodeKind::Action), (310.0, 300.0, 120.0, 36.0)),
                ("Cancel order", node(ActivityNodeKind::Action), (90.0, 300.0, 120.0, 36.0)),
                ("", node(ActivityNodeKind::ActivityFinal), (360.0, 400.0, 20.0, 20.0)),
                ("", node(ActivityNodeKind::ActivityFinal), (140.0, 400.0, 20.0, 20.0)),
            ] {
                let bounds = Rect::new(x, y, w, h);
                let element = tx.create(activity, ElementData::new(name, kind))?;
                let presentation = tx.add_node(activity_diagram, Some(element), bounds)?;
                nodes.push((element, presentation));
            }
            let [_, _, initial, check, decision, ship, cancel, shipped, cancelled] = nodes[..]
            else {
                unreachable!()
            };
            for (from, to, guard, waypoints) in [
                (initial, check, "", vec![]),
                (check, decision, "", vec![]),
                (decision, ship, "in stock", vec![Point::new(370.0, 238.0)]),
                (decision, cancel, "else", vec![]),
                (ship, shipped, "", vec![]),
                (cancel, cancelled, "", vec![]),
            ] {
                let kind = ElementKind::ActivityEdge(ActivityEdgeProps {
                    source: from.0,
                    target: to.0,
                    guard: guard.into(),
                });
                let flow = tx.create(activity, ElementData::new("", kind))?;
                tx.add_edge(activity_diagram, Some(flow), from.1, to.1, waypoints)?;
            }

            // Components: the shop uses payment, which billing provides; shop.jar holds the shop.
            let classifier = ClassifierProps::default();
            let shop = tx.create(
                domain,
                ElementData::new("Shop", ElementKind::Component(classifier.clone())),
            )?;
            let billing = tx.create(
                domain,
                ElementData::new("Billing", ElementKind::Component(classifier.clone())),
            )?;
            let payment =
                tx.create(domain, ElementData::new("Payment", ElementKind::interface()))?;
            let jar = tx.create(
                domain,
                ElementData::new("shop.jar", ElementKind::Artifact(classifier.clone())),
            )?;
            let provides = tx.create(
                domain,
                ElementData::new(
                    "",
                    ElementKind::Realization(DirectedProps { client: billing, supplier: payment }),
                ),
            )?;
            let uses = tx.create(
                domain,
                ElementData::new(
                    "",
                    ElementKind::Dependency(DirectedProps { client: shop, supplier: payment }),
                )
                .with_stereotype("use"),
            )?;
            let manifests = tx.create(
                domain,
                ElementData::new(
                    "",
                    ElementKind::Dependency(DirectedProps { client: jar, supplier: shop }),
                )
                .with_stereotype("manifest"),
            )?;
            let component_diagram = tx.create(
                domain,
                ElementData::new("Components", ElementKind::diagram(DiagramKind::Component)),
            )?;
            let node = |tx: &mut crate::Tx<'_>, element, (x, y, w, h)| {
                tx.add_node(component_diagram, Some(element), Rect::new(x, y, w, h))
            };
            let n_shop = node(tx, shop, (60.0, 60.0, 140.0, 60.0))?;
            let n_payment = node(tx, payment, (300.0, 60.0, 140.0, 60.0))?;
            let n_billing = node(tx, billing, (540.0, 60.0, 140.0, 60.0))?;
            let n_jar = node(tx, jar, (60.0, 220.0, 140.0, 60.0))?;
            tx.add_edge(component_diagram, Some(uses), n_shop, n_payment, vec![])?;
            tx.add_edge(component_diagram, Some(provides), n_billing, n_payment, vec![])?;
            tx.add_edge(component_diagram, Some(manifests), n_jar, n_shop, vec![])?;

            // Deployment: the shop runs on web1, an application server, next to the database.
            let app_server = tx.create(
                domain,
                ElementData::new("AppServer", ElementKind::Node(classifier.clone())),
            )?;
            let db_server = tx.create(
                domain,
                ElementData::new("DBServer", ElementKind::Node(classifier.clone())),
            )?;
            let network = tx.create(
                domain,
                ElementData::new("", ElementKind::association(app_server, db_server)),
            )?;
            let web1 = tx.create(
                domain,
                ElementData::new(
                    "web1",
                    ElementKind::Instance(InstanceProps {
                        instance: InstanceKind::Node,
                        classifier: Some(app_server),
                    }),
                ),
            )?;
            let running = tx.create(
                domain,
                ElementData::new(
                    "",
                    ElementKind::Instance(InstanceProps {
                        instance: InstanceKind::Component,
                        classifier: Some(shop),
                    }),
                ),
            )?;
            let deployment_diagram = tx.create(
                domain,
                ElementData::new("Deployment", ElementKind::diagram(DiagramKind::Deployment)),
            )?;
            let place = |tx: &mut crate::Tx<'_>, element, (x, y, w, h)| {
                tx.add_node(deployment_diagram, Some(element), Rect::new(x, y, w, h))
            };
            let n_web1 = place(tx, web1, (60.0, 60.0, 220.0, 140.0))?;
            place(tx, running, (90.0, 110.0, 140.0, 60.0))?;
            let n_app = place(tx, app_server, (60.0, 260.0, 160.0, 100.0))?;
            let n_db = place(tx, db_server, (360.0, 260.0, 160.0, 100.0))?;
            tx.add_edge(deployment_diagram, Some(network), n_app, n_db, vec![])?;
            let _ = n_web1;

            // Objects: Ada has placed order o1, an instance of the order–customer association.
            let object = |classifier| {
                ElementKind::Instance(InstanceProps {
                    instance: InstanceKind::Object,
                    classifier: Some(classifier),
                })
            };
            let ada = tx.create(domain, ElementData::new("ada", object(customer)))?;
            let o1 = tx.create(domain, ElementData::new("o1", object(order)))?;
            let slot = |tx: &mut crate::Tx<'_>, owner, attribute, value: &str| {
                let props = SlotProps { attribute: Some(attribute), value: value.into() };
                let name = tx.model().element(attribute)?.name().to_owned();
                tx.create(owner, ElementData::new(name, ElementKind::Slot(props)))
            };
            let attribute = |tx: &crate::Tx<'_>, class: Id| tx.model().children(class)[0];
            let name = attribute(tx, customer);
            slot(tx, ada, name, "\"Ada\"")?;
            let total = attribute(tx, order);
            slot(tx, o1, total, "120")?;
            let link = ElementKind::Link(LinkProps {
                ends: [
                    LinkEnd::new(o1),
                    LinkEnd {
                        role: "customer".into(),
                        navigability: crate::Navigability::Navigable,
                        ..LinkEnd::new(ada)
                    },
                ],
                association: Some(order_customer),
            });
            let placed = tx.create(domain, ElementData::new("", link))?;
            let object_diagram = tx.create(
                domain,
                ElementData::new("Orders", ElementKind::diagram(DiagramKind::Class)),
            )?;
            let n_ada =
                tx.add_node(object_diagram, Some(ada), Rect::new(80.0, 80.0, 140.0, 50.0))?;
            let n_o1 =
                tx.add_node(object_diagram, Some(o1), Rect::new(380.0, 80.0, 140.0, 50.0))?;
            tx.add_edge(object_diagram, Some(placed), n_o1, n_ada, vec![])?;

            // The order's life: filled while open, then shipped or cancelled.
            let machine =
                tx.create(order, ElementData::new("Order lifecycle", ElementKind::StateMachine))?;
            let state_diagram = tx.create(
                machine,
                ElementData::new(
                    "Order lifecycle",
                    ElementKind::diagram(DiagramKind::StateMachine),
                ),
            )?;
            let state = |entry: &str| {
                ElementKind::State(StateProps { entry: entry.into(), ..Default::default() })
            };
            let initial = || ElementKind::pseudostate(PseudostateKind::Initial);
            let mut vertices: Vec<(Id, Id)> = Vec::new();
            // (owner index in `vertices`, name, kind, bounds); composite states come first.
            for (owner, name, kind, (x, y, w, h)) in [
                (None, "", initial(), (40.0, 135.0, 20.0, 20.0)),
                (None, "Open", state(""), (100.0, 60.0, 300.0, 170.0)),
                (Some(1), "", initial(), (115.0, 130.0, 20.0, 20.0)),
                (Some(1), "Empty", state(""), (160.0, 120.0, 80.0, 40.0)),
                (Some(1), "Filled", state(""), (290.0, 120.0, 80.0, 40.0)),
                (None, "Submitted", state("check stock"), (480.0, 115.0, 120.0, 60.0)),
                (None, "Shipped", state(""), (680.0, 60.0, 100.0, 40.0)),
                (None, "Cancelled", state(""), (680.0, 180.0, 100.0, 40.0)),
                (None, "", ElementKind::FinalState, (850.0, 135.0, 20.0, 20.0)),
            ] {
                let owner = owner.map_or(machine, |i: usize| vertices[i].0);
                let element = tx.create(owner, ElementData::new(name, kind))?;
                let presentation =
                    tx.add_node(state_diagram, Some(element), Rect::new(x, y, w, h))?;
                vertices.push((element, presentation));
            }
            let [start, open, inner, empty, filled, submitted, shipped, cancelled, done] =
                vertices[..]
            else {
                unreachable!()
            };
            for (from, to, (trigger, guard, effect), waypoints) in [
                (start, open, ("", "", ""), vec![]),
                (inner, empty, ("", "", ""), vec![]),
                (empty, filled, ("add item", "", ""), vec![]),
                // A self-transition loops at the top right corner.
                (
                    filled,
                    filled,
                    ("add item", "", ""),
                    vec![
                        Point::new(388.0, 140.0),
                        Point::new(388.0, 102.0),
                        Point::new(345.0, 102.0),
                    ],
                ),
                (open, submitted, ("submit", "", ""), vec![]),
                (submitted, shipped, ("", "in stock", "ship"), vec![]),
                (submitted, cancelled, ("cancel", "", ""), vec![]),
                (shipped, done, ("", "", ""), vec![]),
                (cancelled, done, ("", "", ""), vec![]),
            ] {
                let kind = ElementKind::Transition(TransitionProps {
                    source: from.0,
                    target: to.0,
                    trigger: trigger.into(),
                    guard: guard.into(),
                    effect: effect.into(),
                });
                let transition = tx.create(machine, ElementData::new("", kind))?;
                tx.add_edge(state_diagram, Some(transition), from.1, to.1, waypoints)?;
            }

            // What the orders must do: a requirement containing another one, which the order
            // satisfies and a test case verifies.
            let requirement = |identifier: &str, text: &str| {
                ElementKind::Requirement(RequirementProps {
                    identifier: identifier.into(),
                    text: text.into(),
                })
            };
            let orders = tx.create(
                domain,
                ElementData::new("Orders", requirement("REQ-1", "Customers order goods.")),
            )?;
            let totals = tx.create(
                orders,
                ElementData::new("Totals", requirement("REQ-1.1", "An order shows its total.")),
            )?;
            let test = tx.create(
                domain,
                ElementData::new(
                    "Total test",
                    ElementKind::TestCase(TestCaseProps { identifier: "TC-1".into() }),
                ),
            )?;
            let relation = |client: Id, supplier: Id, r: RequirementRelation| {
                ElementData::new("", ElementKind::Dependency(DirectedProps { client, supplier }))
                    .with_stereotype(r.stereotype())
            };
            let verify = tx.create(domain, relation(test, totals, RequirementRelation::Verify))?;
            let satisfy =
                tx.create(domain, relation(order, totals, RequirementRelation::Satisfy))?;
            let requirement_diagram = tx.create(
                domain,
                ElementData::new("Requirements", ElementKind::diagram(DiagramKind::Requirement)),
            )?;
            let n_orders = tx.add_node(
                requirement_diagram,
                Some(orders),
                Rect::new(80.0, 80.0, 115.0, 76.375),
            )?;
            let n_totals = tx.add_node(
                requirement_diagram,
                Some(totals),
                Rect::new(80.0, 240.0, 115.0, 91.469),
            )?;
            let n_test =
                tx.add_node(requirement_diagram, Some(test), Rect::new(320.0, 80.0, 98.0, 68.19))?;
            let n_order = tx.add_node(
                requirement_diagram,
                Some(order),
                Rect::new(320.0, 260.0, 160.0, 100.0),
            )?;
            tx.add_edge(requirement_diagram, Some(totals), n_orders, n_totals, vec![])?;
            tx.add_edge(requirement_diagram, Some(verify), n_test, n_totals, vec![])?;
            tx.add_edge(requirement_diagram, Some(satisfy), n_order, n_totals, vec![])?;
            // The same requirements as a table, which lists them by itself.
            tx.create(
                domain,
                ElementData::new(
                    "Requirement table",
                    ElementKind::diagram(DiagramKind::RequirementTable),
                ),
            )?;
            // What the order depends on and what depends on it, computed from the model.
            let trace = ElementKind::Diagram(DiagramProps {
                trace: TraceabilityProps { root: Some(order), depth: 2, ..Default::default() },
                ..DiagramProps::new(DiagramKind::TraceabilityMap)
            });
            tx.create(domain, ElementData::new("Order trace", trace))?;
            // An order's states along a time axis: the customer submits it, the order is
            // checked, then shipped within a bound.
            let life =
                tx.create(domain, ElementData::new("Order life", ElementKind::Interaction))?;
            let timeline =
                |states: &[&str], changes: &[(u32, u32)]| crate::timing::LifelineTiming {
                    states: states.iter().map(|s| s.to_string()).collect(),
                    changes: changes
                        .iter()
                        .map(|&(tick, state)| crate::timing::StateChange {
                            tick,
                            state,
                            continuous: false,
                        })
                        .collect(),
                };
            let shopper = tx.create(
                life,
                ElementData::new(
                    "c",
                    ElementKind::Lifeline(LifelineProps {
                        represents: Some(customer),
                        timing: timeline(&["Browsing", "Waiting"], &[(0, 0), (2, 1), (6, 0)]),
                    }),
                ),
            )?;
            let parcel = tx.create(
                life,
                ElementData::new(
                    "o",
                    ElementKind::Lifeline(LifelineProps {
                        represents: Some(order),
                        timing: timeline(
                            &["Open", "Checked", "Shipped"],
                            &[(0, 0), (3, 1), (5, 2)],
                        ),
                    }),
                ),
            )?;
            let kind = ElementKind::Diagram(DiagramProps {
                timing: crate::timing::TimingProps::numbered(8),
                ..DiagramProps::new(DiagramKind::Timing)
            });
            let timing_diagram = tx.create(life, ElementData::new("Order life", kind))?;
            let lane = Rect::new(10.0, 50.0, 0.0, 40.0);
            let shopper_lane = tx.add_node(timing_diagram, Some(shopper), lane)?;
            let parcel_lane = tx.add_node(timing_diagram, Some(parcel), lane)?;
            let submit_order = tx.create(
                life,
                ElementData::new(
                    "submit",
                    ElementKind::message(MessageSort::Asynchronous, shopper, parcel),
                ),
            )?;
            tx.add_presentation(
                timing_diagram,
                Presentation {
                    id: Id::generate(),
                    element: Some(submit_order),
                    shape: Shape::TimingMessage {
                        source: shopper_lane,
                        target: parcel_lane,
                        send: 2.0,
                        receive: 3.0,
                        labels: Default::default(),
                    },
                    style: Default::default(),
                },
            )?;
            let bound = tx.create(
                life,
                ElementData::new(
                    "0..2",
                    ElementKind::DurationConstraint(crate::element::DurationConstraintProps {
                        from: parcel,
                        to: parcel,
                    }),
                ),
            )?;
            tx.add_presentation(
                timing_diagram,
                Presentation {
                    id: Id::generate(),
                    element: Some(bound),
                    shape: Shape::TimingSpan { from: 3.0, to: 5.0, y: 250.0 },
                    style: Default::default(),
                },
            )?;
            // What placing an order does with the classes: it reads the customer and creates
            // the order.
            let matrix = ElementKind::Diagram(DiagramProps {
                crud: CrudMatrixProps {
                    rows: vec![CrudGroup {
                        diagram: Some(use_case_diagram),
                        members: vec![place_order],
                    }],
                    columns: vec![CrudGroup {
                        diagram: Some(class_diagram),
                        members: vec![customer, order, premium],
                    }],
                    ..Default::default()
                },
                ..DiagramProps::new(DiagramKind::CrudMatrix)
            });
            tx.create(domain, ElementData::new("CRUD", matrix))?;
            for (data, access) in [(customer, "R"), (order, "C")] {
                let kind = ElementKind::CrudAccess(CrudAccessProps {
                    function: place_order,
                    data,
                    access: Crud::parse(access),
                });
                tx.create(root, ElementData::new("", kind))?;
            }

            // A mind map of what the shop needs: topics are presentations, with a link and a
            // cloud.
            let map = tx.create(
                domain,
                ElementData::new("Ideas", ElementKind::diagram(DiagramKind::MindMap)),
            )?;
            let topic = |text: &str, parent: Option<Id>, bounds: Rect, left: bool| {
                let mut p = Presentation::node(None, bounds);
                p.shape = Shape::Topic {
                    bounds,
                    text: text.into(),
                    parent,
                    floating: false,
                    left,
                    folded: false,
                    boundary: false,
                };
                p
            };
            let central = tx.add_presentation(
                map,
                topic("Shop", None, Rect::new(200.0, 100.0, 70.0, 33.0), false),
            )?;
            let mut payment =
                topic("Payment", Some(central), Rect::new(310.0, 70.0, 90.0, 28.0), false);
            payment.style.stroke = Some(Color::rgb(0x66, 0xCC, 0xFF));
            let payment = tx.add_presentation(map, payment)?;
            let mut delivery =
                topic("Delivery", Some(central), Rect::new(70.0, 110.0, 90.0, 28.0), true);
            if let Shape::Topic { boundary, .. } = &mut delivery.shape {
                *boundary = true;
            }
            let delivery = tx.add_presentation(map, delivery)?;
            let invoice = tx.add_presentation(
                map,
                topic("Invoice", Some(payment), Rect::new(420.0, 70.0, 60.0, 23.0), false),
            )?;
            tx.add_edge(map, None, invoice, delivery, vec![])?;

            // A flowchart: billing reads the order from the database, prints the invoice or
            // asks again.
            let billing_activity =
                tx.create(domain, ElementData::new("Bill order", ElementKind::Activity))?;
            let flowchart = tx.create(
                billing_activity,
                ElementData::new("Bill order", ElementKind::diagram(DiagramKind::Flowchart)),
            )?;
            let mut steps = Vec::new();
            for (name, shape, (x, y, w, h)) in [
                ("", None, (110.0, 40.0, 20.0, 20.0)),
                ("Read order", Some(crate::FlowShape::Database), (80.0, 90.0, 80.0, 40.0)),
                ("Paid?", Some(crate::FlowShape::Decision), (80.0, 160.0, 80.0, 40.0)),
                ("Print invoice", Some(crate::FlowShape::Document), (80.0, 240.0, 80.0, 50.0)),
                ("Remind customer", Some(crate::FlowShape::Process), (230.0, 160.0, 100.0, 40.0)),
                ("", None, (110.0, 330.0, 20.0, 20.0)),
            ] {
                let kind = match shape {
                    Some(_) => ElementKind::activity_node(ActivityNodeKind::Action),
                    None if steps.is_empty() => {
                        ElementKind::activity_node(ActivityNodeKind::Initial)
                    }
                    None => ElementKind::activity_node(ActivityNodeKind::ActivityFinal),
                };
                let mut data = ElementData::new(name, kind);
                if let Some(shape) = shape {
                    data = data.with_stereotype(shape.stereotype());
                }
                let element = tx.create(billing_activity, data)?;
                let presentation = tx.add_node(flowchart, Some(element), Rect::new(x, y, w, h))?;
                if shape.is_some() {
                    tx.update_presentation(flowchart, presentation, |p| p.style.iconic = true)?;
                }
                steps.push((element, presentation));
            }
            let [start, read, paid, print, remind, end] = steps[..] else { unreachable!() };
            for (from, to, guard) in [
                (start, read, ""),
                (read, paid, ""),
                (paid, print, "yes"),
                (paid, remind, "no"),
                (print, end, ""),
            ] {
                let kind = ElementKind::ActivityEdge(ActivityEdgeProps {
                    source: from.0,
                    target: to.0,
                    guard: guard.into(),
                });
                let flow = tx.create(billing_activity, ElementData::new("", kind))?;
                tx.add_edge(flowchart, Some(flow), from.1, to.1, vec![])?;
            }

            // A data flow diagram: the customer's order goes through checking into the order
            // store, the invoice back to the customer.
            let data_flow = tx.create(
                domain,
                ElementData::new("Order data", ElementKind::diagram(DiagramKind::DataFlow)),
            )?;
            let process = |number: &str| {
                ElementKind::DfdProcess(crate::DfdProcessProps {
                    identifier: number.into(),
                    ..Default::default()
                })
            };
            let mut nodes = Vec::new();
            for (name, kind, (x, y, w, h)) in [
                ("Customer", ElementKind::ExternalEntity, (40.0, 60.0, 80.0, 25.09375)),
                ("Check order", process("1"), (220.0, 30.0, 90.0, 90.0)),
                ("Bill order", process("2"), (220.0, 200.0, 90.0, 90.0)),
                ("Orders", ElementKind::DataStore, (420.0, 140.0, 70.0, 25.09375)),
            ] {
                let element = tx.create(domain, ElementData::new(name, kind))?;
                let node = tx.add_node(data_flow, Some(element), Rect::new(x, y, w, h))?;
                nodes.push((element, node));
            }
            let [customer_entity, check, bill, orders] = nodes[..] else { unreachable!() };
            for (from, to, data) in [
                (customer_entity, check, "Order"),
                (check, orders, "Checked order"),
                (orders, bill, "Order"),
                (bill, customer_entity, "Invoice"),
            ] {
                let kind = ElementKind::DataFlow(crate::DataFlowProps {
                    source: from.0,
                    target: to.0,
                    both_ways: false,
                });
                let flow = tx.create(domain, ElementData::new(data, kind))?;
                tx.add_edge(data_flow, Some(flow), from.1, to.1, vec![])?;
            }

            Ok(OrderSystem {
                domain,
                customer,
                order,
                order_customer,
                premium,
                premium_generalization,
                class_diagram,
                use_case_diagram,
                sequence_diagram,
                customer_lifeline,
                activity_diagram,
                state_diagram,
                component_diagram,
                deployment_diagram,
                object_diagram,
                requirement_diagram,
            })
        })
        .expect("sample model is valid");
    doc.clear_history();
    (doc, ids)
}
